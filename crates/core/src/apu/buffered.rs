// SPDX-License-Identifier: Unlicense

//! The emulation thread records routed DAC levels. One ordered worker owns the
//! filter history until synchronous playback resumes.
use std::io;
use std::sync::{Mutex, mpsc};
use std::thread;

use super::mixer::{MixInput, Mixer, StereoSample};

#[derive(Clone, Copy, Default, PartialEq)]
struct Run {
    dots: u64,
    input: MixInput,
    monitor: Option<MixInput>,
}

#[derive(Clone)]
pub(super) struct Filters {
    pub(super) canonical: Mixer,
    pub(super) monitor: Option<Mixer>,
}

#[derive(Default)]
struct Samples {
    playback: Vec<StereoSample>,
    last_canonical: Option<StereoSample>,
}

impl Filters {
    fn render(
        &mut self,
        run: Run,
        mut emit: impl FnMut(Option<StereoSample>, Option<StereoSample>),
    ) {
        if let (Some(monitor), Some(input)) = (&mut self.monitor, run.monitor) {
            self.canonical
                .render_run(run.input, run.dots, |s| emit(Some(s), None));
            monitor.render_run(input, run.dots, |s| emit(None, Some(s)));
        } else {
            self.canonical
                .render_run(run.input, run.dots, |s| emit(Some(s), Some(s)));
        }
    }
}

enum Job {
    Render(Vec<Run>),
    Snapshot(mpsc::SyncSender<Filters>),
}

pub(super) struct Buffered {
    jobs: mpsc::SyncSender<Job>,
    // Only the emulation thread receives. A mutex preserves GameBoy: Sync.
    results: Mutex<mpsc::Receiver<Samples>>,
    rendering: bool,
    runs: Vec<Run>,
    current: Run,
}

impl Buffered {
    pub(super) fn new(mut filters: Filters) -> io::Result<Self> {
        let (jobs, incoming) = mpsc::sync_channel(1);
        let (results, completed) = mpsc::channel();
        thread::Builder::new()
            .name("Game Boy audio".into())
            .spawn(move || {
                while let Ok(job) = incoming.recv() {
                    match job {
                        Job::Render(runs) => {
                            let mut samples = Samples::default();
                            for run in runs {
                                filters.render(run, |canonical, playback| {
                                    if canonical.is_some() {
                                        samples.last_canonical = canonical;
                                    }
                                    samples.playback.extend(playback);
                                });
                            }

                            if results.send(samples).is_err() {
                                break;
                            }
                        }
                        Job::Snapshot(reply) => {
                            if reply.send(filters.clone()).is_err() {
                                break;
                            }
                        }
                    }
                }
            })?;
        Ok(Self {
            jobs,
            results: Mutex::new(completed),
            rendering: false,
            runs: Vec::new(),
            current: Run::default(),
        })
    }

    pub(super) fn set_input(&mut self, input: MixInput, monitor: Option<MixInput>) {
        if self.current.input != input || self.current.monitor != monitor {
            self.finish_run();
            self.current.input = input;
            self.current.monitor = monitor;
        }
    }

    pub(super) fn hold(&mut self, dots: u64) {
        self.current.dots += dots;
    }

    fn finish_run(&mut self) {
        if self.current.dots != 0 {
            self.runs.push(self.current);
            self.current.dots = 0;
        }
    }

    fn submit(&mut self) {
        self.finish_run();
        if !self.runs.is_empty() {
            self.jobs
                .send(Job::Render(std::mem::take(&mut self.runs)))
                .unwrap_or_else(|_| unreachable!("audio worker stopped"));
            self.rendering = true;
        }
    }

    fn collect(&mut self) -> Samples {
        if !std::mem::take(&mut self.rendering) {
            return Samples::default();
        }
        self.results
            .get_mut()
            .unwrap_or_else(|e| e.into_inner())
            .recv()
            .unwrap_or_else(|_| unreachable!("audio worker stopped"))
    }

    pub(super) fn drain(&mut self, out: &mut Vec<StereoSample>, wait: bool) {
        out.append(&mut self.collect().playback);
        self.submit();
        if wait {
            out.append(&mut self.collect().playback);
        }
    }

    pub(super) fn snapshot(&self) -> Filters {
        // The request follows any submitted batch. Replay only the unsubmitted
        // tail on the copy so an immutable save never consumes playback.
        let (reply, result) = mpsc::sync_channel(1);
        self.jobs
            .send(Job::Snapshot(reply))
            .unwrap_or_else(|_| unreachable!("audio worker stopped"));
        let mut filters = result
            .recv()
            .unwrap_or_else(|_| unreachable!("audio worker stopped"));
        for &run in &self.runs {
            filters.render(run, |_, _| {});
        }

        if self.current.dots != 0 {
            filters.render(self.current, |_, _| {});
        }

        filters
    }

    pub(super) fn finish(mut self) -> Filters {
        let previous = self.collect();

        self.submit();

        let latest = self.collect();
        let last = latest.last_canonical.or(previous.last_canonical);
        let monitored = latest.playback.last().or(previous.playback.last()).copied();
        let mut filters = self.snapshot();

        if last.is_some() {
            filters.canonical.sample = last;
        }

        if let Some(monitor) = &mut filters.monitor
            && monitored.is_some()
        {
            monitor.sample = monitored;
        }

        filters
    }
}
