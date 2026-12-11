// SPDX-License-Identifier: Unlicense

use std::error::Error;
use std::path::{Path, PathBuf};
use std::time::Instant;

use super_rust_boy_core::{Cartridge, HardwareModel, ModelCompatibility};

use super::{
    cheats::{self, CheatEntry},
    state,
};

use crate::{
    Boot,
    game::{Game, load_cartridge, read_boot_rom},
    save_file::{self, SaveFileError},
};

pub(super) struct Session {
    current: Option<(PathBuf, Game)>,
    model_selection: Option<HardwareModel>,
    model_compatibility: ModelCompatibility,
    default_boot: Boot,
    boot_overrides: Vec<(HardwareModel, Boot)>,
    pending_boot: Option<Boot>,
    sgb_border: bool,
    save_override: Option<(PathBuf, PathBuf)>,
    real_time_rtc: bool,
    rtc_sampled_at: Instant,
    cheat_entries: Result<Vec<CheatEntry>, String>,
}

impl Session {
    pub(super) fn new(
        rom: Option<(&Path, Cartridge)>,
        save: Option<PathBuf>,
        model_selection: Option<HardwareModel>,
        model_compatibility: ModelCompatibility,
        boot: Boot,
        mut boot_overrides: Vec<(HardwareModel, Boot)>,
        sgb_border: bool,
    ) -> Result<Self, Box<dyn Error>> {
        let save_override = save
            .map(|save| {
                let (rom, _) = rom.as_ref().ok_or("--save requires an initial ROM")?;
                Ok::<_, Box<dyn Error>>((canonical_rom(rom)?, save))
            })
            .transpose()?;
        let mut pending_boot = None;
        let default_boot = match boot {
            Boot::Stock(_) => {
                if let Some(model) = model_selection {
                    boot_overrides.retain(|(entry, _)| *entry != model);
                    boot_overrides.push((model, boot));
                } else {
                    // In automatic mode, bind the override only after a ROM
                    // has successfully opened on its detected model.
                    pending_boot = Some(boot);
                }
                Boot::Builtin
            }
            Boot::Skip => {
                boot_overrides.clear();
                Boot::Skip
            }
            Boot::Builtin => Boot::Builtin,
        };

        let mut session = Self {
            current: None,
            model_selection,
            model_compatibility,
            default_boot,
            boot_overrides,
            pending_boot,
            sgb_border,
            save_override,
            real_time_rtc: false,
            rtc_sampled_at: Instant::now(),
            cheat_entries: Ok(Vec::new()),
        };

        if let Some((path, cart)) = rom {
            session.open_cartridge(path, cart)?;
        }

        Ok(session)
    }

    pub(super) fn switch_to(&mut self, path: &Path) -> Result<(), Box<dyn Error>> {
        self.open_cartridge(path, load_cartridge(path)?)
    }

    fn open_cartridge(&mut self, path: &Path, cart: Cartridge) -> Result<(), Box<dyn Error>> {
        let model = self.model_selection.unwrap_or_else(|| cart.default_model());
        let boot = self
            .pending_boot
            .as_ref()
            .unwrap_or_else(|| self.boot_for(model))
            .clone();
        let game = self.load(path, cart, model, &boot)?;
        if let Some(boot) = self.pending_boot.take() {
            self.set_boot_override(model, boot);
        }

        self.set_current(path.to_path_buf(), game);

        Ok(())
    }

    fn set_current(&mut self, path: PathBuf, mut game: Game) {
        game.gb.set_rtc_external_clock(self.real_time_rtc);
        self.cheat_entries = cheats::load(&path, &game.gb);
        if let Ok(entries) = &self.cheat_entries {
            cheats::apply(&mut game.gb, entries);
        }
        self.current = Some((path, game));
        self.rtc_sampled_at = Instant::now();
    }

    pub(super) fn cheat_entries(&self) -> &Result<Vec<CheatEntry>, String> {
        &self.cheat_entries
    }

    pub(super) fn save_cheats(&mut self, entries: &[CheatEntry]) -> Result<(), Box<dyn Error>> {
        let (path, game) = self.current.as_mut().ok_or("No ROM is loaded")?;

        cheats::store(path, &game.gb, entries)?;
        cheats::apply(&mut game.gb, entries);

        self.cheat_entries = Ok(entries.to_vec());

        Ok(())
    }

    pub(super) fn real_time_rtc(&self) -> bool {
        self.real_time_rtc
    }

    pub(super) fn set_real_time_rtc(&mut self, enabled: bool, now: Instant) {
        self.sync_rtc(now);
        self.real_time_rtc = enabled;
        self.rtc_sampled_at = now;
        if let Some(game) = self.game_mut() {
            game.gb.set_rtc_external_clock(enabled);
        }
    }

    pub(super) fn sync_rtc(&mut self, now: Instant) {
        if self.real_time_rtc
            && let Some(elapsed) = now.checked_duration_since(self.rtc_sampled_at)
        {
            self.rtc_sampled_at = now;
            if let Some(game) = self.game_mut() {
                game.gb.advance_external_rtc(elapsed);
            }
        }
    }

    pub(super) fn save_state(&mut self) -> Result<(), SaveFileError> {
        self.sync_rtc(Instant::now());
        if let Some((rom, game)) = &self.current {
            state::store(&game.gb, &state::path_for(rom))?;
        }
        Ok(())
    }

    pub(super) fn import_sav(&mut self, path: &Path) -> Result<(), Box<dyn Error>> {
        self.sync_rtc(Instant::now());

        let now = save_file::timestamp(path, "import save")?;
        let (rom, current) = self.current.as_ref().ok_or("No ROM is loaded")?;
        let mut game = current.import_sav(rom, path, self.boot(), self.model_compatibility, now)?;

        game.set_sgb_border(self.sgb_border);

        // Only replace the live game once the new native save is on disk.
        game.store()?;
        self.set_current(rom.clone(), game);

        Ok(())
    }

    pub(super) fn export_sav(&mut self, path: &Path) -> Result<(), Box<dyn Error>> {
        self.sync_rtc(Instant::now());

        let now = save_file::timestamp(path, "export save")?;
        let (rom, game) = self.current.as_ref().ok_or("No ROM is loaded")?;

        Ok(game.export_sav(rom, path, now)?)
    }

    pub(super) fn load_state(&mut self) -> Result<bool, SaveFileError> {
        let Some((rom, game)) = &mut self.current else {
            return Ok(false);
        };

        state::load(&mut game.gb, &state::path_for(rom))?;
        // Start counting from the restored clock, not from the snapshot's
        // age or the last host update before the load.
        self.rtc_sampled_at = Instant::now();
        if game.gb.supports_sgb()
            && !matches!(game.gb.model(), HardwareModel::Sgb | HardwareModel::Sgb2)
        {
            self.sgb_border = game.gb.sgb_border_enabled();
        }

        Ok(true)
    }

    pub(super) fn reset(&mut self) -> Result<bool, Box<dyn Error>> {
        let Some(path) = self.rom().map(Path::to_path_buf) else {
            return Ok(false);
        };
        self.switch_to(&path)?;

        Ok(true)
    }

    pub(super) fn model(&self) -> HardwareModel {
        self.game().map_or_else(
            || self.model_selection.unwrap_or_default(),
            |game| game.gb.model(),
        )
    }

    pub(super) fn model_selection(&self) -> Option<HardwareModel> {
        self.model_selection
    }

    pub(super) fn rom(&self) -> Option<&Path> {
        self.current.as_ref().map(|(path, _)| path.as_path())
    }

    pub(super) fn game_mut(&mut self) -> Option<&mut Game> {
        self.current.as_mut().map(|(_, game)| game)
    }

    pub(super) fn game(&self) -> Option<&Game> {
        self.current.as_ref().map(|(_, game)| game)
    }

    pub(super) fn sgb_border(&self) -> bool {
        self.sgb_border
    }

    pub(super) fn set_sgb_border(&mut self, enabled: bool) -> Result<bool, Box<dyn Error>> {
        if self.sgb_border == enabled {
            return Ok(false);
        }
        let previous = self.sgb_border;
        self.sgb_border = enabled;
        if self.game().is_some_and(|game| game.gb.supports_sgb())
            && !matches!(self.model(), HardwareModel::Sgb | HardwareModel::Sgb2)
            && let Some(path) = self.rom().map(Path::to_path_buf)
        {
            if let Err(error) = self.switch_to(&path) {
                self.sgb_border = previous;
                return Err(error);
            }

            return Ok(true);
        }

        Ok(false)
    }

    pub(super) fn boot(&self) -> &Boot {
        self.pending_boot
            .as_ref()
            .unwrap_or_else(|| self.boot_for(self.model()))
    }

    fn boot_for(&self, model: HardwareModel) -> &Boot {
        self.boot_overrides
            .iter()
            .find_map(|(entry, boot)| (*entry == model).then_some(boot))
            .unwrap_or(&self.default_boot)
    }

    pub(super) fn select_boot(&mut self, boot: Boot) -> Result<bool, Box<dyn Error>> {
        if matches!(boot, Boot::Builtin) && matches!(self.boot(), Boot::Builtin) {
            return Ok(false);
        }
        let model = self.model();
        if let Some(path) = self.rom().map(Path::to_path_buf) {
            let game = self.load(&path, load_cartridge(&path)?, model, &boot)?;
            self.set_current(path, game);
        } else if let Boot::Stock(path) = &boot {
            read_boot_rom(path, model)?;
        }

        self.pending_boot = None;
        // Keep the image tied to the exact model it was selected for, even
        // when other revisions use images of the same size.
        self.set_boot_override(model, boot);

        Ok(self.current.is_some())
    }

    fn set_boot_override(&mut self, model: HardwareModel, boot: Boot) {
        if let Some((_, slot)) = self
            .boot_overrides
            .iter_mut()
            .find(|(entry, _)| *entry == model)
        {
            *slot = boot;
        } else {
            self.boot_overrides.push((model, boot));
        }
    }

    pub(super) fn select_model(
        &mut self,
        selection: Option<HardwareModel>,
    ) -> Result<bool, Box<dyn Error>> {
        if selection == self.model_selection {
            return Ok(false);
        }
        let current = self.model();
        if let Some(path) = self.rom().map(Path::to_path_buf)
            && selection != Some(current)
        {
            let cart = load_cartridge(&path)?;
            let model = selection.unwrap_or_else(|| cart.default_model());
            if model != current {
                let boot = self.boot_for(model).clone();
                let game = self.load(&path, cart, model, &boot)?;
                self.set_current(path, game);
                self.model_selection = selection;
                return Ok(true);
            }
        }

        self.model_selection = selection;

        Ok(false)
    }

    fn load(
        &mut self,
        path: &Path,
        cart: Cartridge,
        model: HardwareModel,
        boot: &Boot,
    ) -> Result<Game, Box<dyn Error>> {
        let mut save = None;
        if let Some((initial_rom, override_path)) = &self.save_override
            && canonical_rom(path)? == *initial_rom
        {
            save = Some(override_path.clone());
        }

        // The next ROM might be the current one. Save before rereading its
        // sidecar and keep the current game if either operation fails.
        self.store()?;

        let mut game = Game::start(
            cart,
            path,
            save.as_deref(),
            model,
            boot,
            self.model_compatibility,
            true,
        )?;

        game.set_sgb_border(self.sgb_border);

        Ok(game)
    }

    pub(super) fn store(&mut self) -> Result<(), SaveFileError> {
        self.sync_rtc(Instant::now());
        if let Some((_, game)) = &self.current {
            game.store()?;
        }
        Ok(())
    }
}

fn canonical_rom(path: &Path) -> Result<PathBuf, Box<dyn Error>> {
    path.canonicalize()
        .map_err(|err| format!("{}: {err}", path.display()).into())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use super::*;
    use crate::desktop::battery_rom as fixture;
    use super_rust_boy_core::GameBoy;

    fn start(
        rom: Option<&Path>,
        save: Option<PathBuf>,
        model: HardwareModel,
        boot: Boot,
        sgb_border: bool,
    ) -> Result<Session, Box<dyn Error>> {
        let rom = rom
            .map(|path| load_cartridge(path).map(|cart| (path, cart)))
            .transpose()?;
        Session::new(
            rom,
            save,
            Some(model),
            ModelCompatibility::Check,
            boot,
            Vec::new(),
            sgb_border,
        )
    }

    #[test]
    fn sav_import_restarts_and_saves_only_after_validation_and_export_is_separate() {
        let dir = directory();
        let rom = dir.join("game.gb");
        let source = dir.join("source.sav");
        let native = dir.join("game.gb.srb-save");
        let export = dir.join("export.sav");
        fs::write(&rom, fixture::rom()).unwrap();
        let mut session = start(Some(&rom), None, HardwareModel::Dmg, Boot::Skip, false).unwrap();
        step(&mut session.game_mut().unwrap().gb, 30);
        session.store().unwrap();
        let initial = fs::read(&native).unwrap();
        let tick = session.game().unwrap().gb.tick();
        fs::write(&source, [3]).unwrap();
        let error = session.import_sav(&source).unwrap_err();
        let error = error.downcast_ref::<SaveFileError>().unwrap();
        assert!(matches!(
            error,
            SaveFileError::Battery { path, source: super_rust_boy_core::BatterySaveError::InvalidFormat, .. }
                if *path == source
        ));
        assert_eq!(
            error
                .source()
                .and_then(|cause| cause.downcast_ref::<super_rust_boy_core::BatterySaveError>()),
            Some(&super_rust_boy_core::BatterySaveError::InvalidFormat)
        );
        assert_eq!(session.game().unwrap().gb.tick(), tick);
        assert_eq!(fs::read(&native).unwrap(), initial);

        let raw = vec![0xab; 0x2000];
        fs::write(&source, &raw).unwrap();
        session.import_sav(&source).unwrap();
        assert_eq!(session.game().unwrap().gb.tick(), 0);
        assert_ne!(fs::read(&native).unwrap(), initial);
        session.export_sav(&export).unwrap();
        let exported = fs::read(&export).unwrap();
        assert_eq!(&exported[..raw.len()], &raw);
        assert_eq!(exported.len(), raw.len() + 48);
        assert_eq!(fs::read(&source).unwrap(), raw);
        session.reset().unwrap();
        assert_eq!(
            &session.game().unwrap().gb.export_sav(0).unwrap()[..raw.len()],
            &raw
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn playback_overrides_follow_rom_contents_when_switching_games() {
        use crate::desktop::settings::{PlaybackOverrides, Settings};
        use crate::display_filter::DisplayFilter;

        let dir = directory();
        let path = dir.join("first.gb");
        let renamed = dir.join("renamed.gb");
        let mut image = fixture::rom();
        fs::write(&path, &image).unwrap();
        let mut session = start(Some(&path), None, HardwareModel::Dmg, Boot::Skip, false).unwrap();
        let fingerprint = |session: &Session| session.game().unwrap().gb.cartridge_fingerprint();
        let mut settings = Settings::default();
        settings.set_game_playback(
            fingerprint(&session),
            PlaybackOverrides {
                base: Some(125),
                filter: Some(DisplayFilter::Mgl),
                ..PlaybackOverrides::default()
            },
        );
        let playback = |session: &Session| {
            let (speed, filter) =
                settings.playback(Some(fingerprint(session)), PlaybackOverrides::default());
            (speed.base, filter)
        };
        fs::rename(&path, &renamed).unwrap();
        session.switch_to(&renamed).unwrap();
        assert_eq!(playback(&session), (125, DisplayFilter::Mgl));
        assert!(session.switch_to(&path).is_err());
        assert_eq!(playback(&session), (125, DisplayFilter::Mgl));
        image[0x321] ^= 1;
        fs::write(&path, &image).unwrap();
        session.switch_to(&path).unwrap();
        assert_eq!(playback(&session), (100, DisplayFilter::None));
        session.switch_to(&renamed).unwrap();
        assert_eq!(playback(&session), (125, DisplayFilter::Mgl));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn mixed_cheats_persist_per_rom_without_patching_the_dump_or_snapshot() {
        let dir = directory();
        let first = dir.join("first.gb");
        let second = dir.join("second.gb");
        let original = fixture::rom();
        fs::write(&first, &original).unwrap();
        fs::write(&second, &original).unwrap();
        let mut session = start(Some(&first), None, HardwareModel::Dmg, Boot::Skip, false).unwrap();
        let raw = session.game().unwrap().gb.peek(0x100);
        let entries = [
            CheatEntry {
                codes: vec![
                    "AA1-00F".parse().unwrap(),
                    "017723C1".parse().unwrap(),
                    "018824C1".parse().unwrap(),
                    "019925C1".parse().unwrap(),
                ],
                enabled: true,
                label: "Persistent mixed group".into(),
            },
            CheatEntry {
                codes: vec!["BB1-00F".parse().unwrap()],
                enabled: false,
                label: "Disabled competing patch".into(),
            },
        ];
        session.save_state().unwrap();
        session.save_cheats(&entries).unwrap();
        assert_eq!(session.game().unwrap().gb.peek(0x100), 0xaa);
        assert!(session.load_state().unwrap());
        assert_eq!(session.game().unwrap().gb.peek(0x100), 0xaa);
        assert_eq!(fs::read(&first).unwrap(), original);

        session.switch_to(&second).unwrap();
        assert_eq!(session.game().unwrap().gb.peek(0x100), raw);
        let mut restored =
            start(Some(&first), None, HardwareModel::Dmg, Boot::Skip, false).unwrap();
        assert_eq!(restored.cheat_entries().as_ref().unwrap(), &entries);
        assert_eq!(restored.game().unwrap().gb.peek(0x100), 0xaa);
        let gb = &mut restored.game_mut().unwrap().gb;
        // The patched $AA opcode is legal and the rest of the test ROM
        // eventually parks in a loop.
        step(gb, 18_000);
        assert_eq!(gb.peek(0xc123), 0x77);
        assert_eq!(gb.peek(0xc124), 0x88);
        assert_eq!(gb.peek(0xc125), 0x99);

        let mut disabled = entries.clone();
        disabled[0].enabled = false;
        restored.save_cheats(&disabled).unwrap();
        let gb = &mut restored.game_mut().unwrap().gb;
        assert_eq!(gb.peek(0x100), raw);
        assert_eq!(gb.peek(0xc123), 0x77);
        assert!(gb.poke(0xc123, 0));
        step(gb, 18_000);
        assert_eq!(gb.peek(0xc123), 0);
        restored.reset().unwrap();
        assert_eq!(restored.cheat_entries().as_ref().unwrap(), &disabled);

        let mut replaced_rom = original;
        replaced_rom[0x321] ^= 1;
        fs::write(&first, replaced_rom).unwrap();
        session.switch_to(&first).unwrap();
        assert!(session.cheat_entries().is_err());
        assert_eq!(session.game().unwrap().gb.peek(0x100), raw);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn game_shark_cartridge_ram_persists_in_the_desktop_battery_save() {
        let dir = directory();
        let rom = dir.join("game.gb");
        fs::write(&rom, fixture::rom()).unwrap();
        let open = || start(Some(&rom), None, HardwareModel::Dmg, Boot::Skip, false).unwrap();
        let mut session = open();
        session
            .save_cheats(&[CheatEntry {
                codes: vec!["80773CBE".parse().unwrap()],
                enabled: true,
                label: "Battery RAM patch".into(),
            }])
            .unwrap();
        step(&mut session.game_mut().unwrap().gb, 18_000);
        session.save_cheats(&[]).unwrap();
        session.store().unwrap();

        let restored = open();
        assert!(restored.cheat_entries().as_ref().unwrap().is_empty());
        assert_eq!(
            restored.game().unwrap().gb.export_sav(0).unwrap()[0x1e3c],
            0x77
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn real_time_rtc_advances_without_cpu_steps_and_reanchors_on_state_restore() {
        use super_rust_boy_core::{RtcTime, RtcTimeOfDay};

        let dir = directory();
        let path = dir.join("timed.gb");
        fs::write(&path, fixture::rom()).unwrap();
        let mut session = start(Some(&path), None, HardwareModel::Dmg, Boot::Skip, false).unwrap();
        assert!(!session.real_time_rtc());

        let baseline = Instant::now();
        session.set_real_time_rtc(true, baseline);
        let at = |seconds| {
            Some(RtcTime::Mbc3 {
                days: 0,
                time: RtcTimeOfDay {
                    hours: 0,
                    minutes: 0,
                    seconds,
                },
            })
        };
        session.sync_rtc(baseline + Duration::from_secs(10));
        assert_eq!(session.game().unwrap().gb.tick(), 0);
        assert_eq!(session.game().unwrap().gb.rtc_time(), at(10));
        session.save_state().unwrap();
        session.sync_rtc(baseline + Duration::from_secs(40));
        assert_eq!(session.game().unwrap().gb.rtc_time(), at(40));
        assert!(session.load_state().unwrap());
        assert!(session.real_time_rtc());
        assert_eq!(session.game().unwrap().gb.rtc_time(), at(10));

        let restored_at = session.rtc_sampled_at;
        step(&mut session.game_mut().unwrap().gb, 100);
        session.sync_rtc(restored_at + Duration::from_secs(2));
        assert_eq!(session.game().unwrap().gb.rtc_time(), at(12));
        session.set_real_time_rtc(false, restored_at + Duration::from_secs(3));
        session.sync_rtc(restored_at + Duration::from_secs(30));
        assert_eq!(session.game().unwrap().gb.rtc_time(), at(13));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn quick_state_is_per_rom_and_does_not_write_the_battery_save() {
        let dir = directory();
        let rom = dir.join("game.gb");
        let other = dir.join("other.gb");
        let battery = dir.join("game.gb.srb-save");
        let state = dir.join("game.gb.srb-state");
        fs::write(&rom, fixture::rom()).unwrap();
        fs::write(&other, fixture::rom()).unwrap();
        let mut session = start(Some(&rom), None, HardwareModel::Dmg, Boot::Skip, false).unwrap();

        let missing = session.load_state().unwrap_err();
        assert!(matches!(
            missing,
            SaveFileError::Io { path, source, .. }
                if path == state && source.kind() == std::io::ErrorKind::NotFound
        ));
        fs::write(&state, b"corrupt snapshot").unwrap();
        let invalid = session.load_state().unwrap_err();
        assert!(matches!(
            &invalid,
            SaveFileError::State { path, source: super_rust_boy_core::SaveStateError::Invalid, .. }
                if *path == state
        ));
        assert_eq!(
            invalid
                .source()
                .and_then(|cause| cause.downcast_ref::<super_rust_boy_core::SaveStateError>()),
            Some(&super_rust_boy_core::SaveStateError::Invalid)
        );
        assert_eq!(session.game().unwrap().gb.tick(), 0);
        let gb = &mut session.game_mut().unwrap().gb;
        step(gb, 6);
        let saved_tick = gb.tick();
        assert_eq!(gb.peek(0xa000), 0);
        session.save_state().unwrap();
        assert!(state.is_file());
        assert!(!battery.exists());

        let gb = &mut session.game_mut().unwrap().gb;
        step(gb, 20);
        let later_tick = gb.tick();
        session.store().unwrap();
        let later_battery = fs::read(&battery).unwrap();
        assert!(session.load_state().unwrap());
        let gb = &session.game().unwrap().gb;
        assert_eq!(gb.tick(), saved_tick);
        assert_eq!(gb.peek(0xa000), 0);
        assert_eq!(fs::read(&battery).unwrap(), later_battery);

        step(&mut session.game_mut().unwrap().gb, 20);
        session.save_state().unwrap();
        session.switch_to(&other).unwrap();
        assert!(session.load_state().is_err()); // Same ROM bytes, its own empty slot.
        session.switch_to(&rom).unwrap();
        assert!(session.load_state().unwrap());
        assert_eq!(session.game().unwrap().gb.tick(), later_tick);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reset_preserves_the_save_and_does_not_replace_the_game_if_saving_fails() {
        let dir = directory();
        let path = dir.join("game.gb");
        let save = dir.join("custom.srb-save");
        fs::write(&path, fixture::rom()).unwrap();
        let mut session = start(None, None, HardwareModel::Dmg, Boot::Skip, false).unwrap();
        assert!(!session.reset().unwrap());
        let mut session = start(
            Some(&path),
            Some(save.clone()),
            HardwareModel::Dmg,
            Boot::Skip,
            false,
        )
        .unwrap();
        let gb = &mut session.game_mut().unwrap().gb;
        step(gb, 60);
        let tick = gb.tick();

        fs::create_dir(&save).unwrap();
        assert!(
            session
                .reset()
                .unwrap_err()
                .to_string()
                .contains("could not write save")
        );
        assert_eq!(session.game().unwrap().gb.tick(), tick);
        fs::remove_dir(&save).unwrap();

        assert!(session.reset().unwrap());
        assert_eq!(session.rom(), Some(path.as_path()));
        assert!(matches!(session.boot(), Boot::Skip));
        let gb = &mut session.game_mut().unwrap().gb;
        assert_eq!(gb.tick(), 0);
        step(gb, 6);
        assert_eq!(gb.peek(0xa000), 1);
        assert!(save.is_file());
        assert!(!dir.join("game.gb.srb-save").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    fn step(gb: &mut GameBoy, cycles: usize) {
        for _ in 0..cycles {
            gb.step_machine_cycle().unwrap();
        }
    }

    fn directory() -> PathBuf {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let dir = std::env::temp_dir().join(format!(
            "srb-switch-test-{}-{}",
            std::process::id(),
            now.as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn opening_from_empty_and_switching_preserves_battery_ram_and_rtc() {
        let dir = directory();
        let a = dir.join("a.gb");
        let b = dir.join("b.gb");
        let a_save = dir.join("a.gb.srb-save");
        let b_save = dir.join("b.gb.srb-save");
        let rom = fixture::rom();
        fs::write(&a, &rom).unwrap();
        fs::write(&b, &rom).unwrap();

        let mut session = start(None, None, HardwareModel::Dmg, Boot::Skip, false).unwrap();
        assert!(session.rom().is_none());
        session.switch_to(&a).unwrap();
        step(&mut session.game_mut().unwrap().gb, 60);
        assert!(!a_save.exists());
        session.switch_to(&b).unwrap();
        let first = fs::read(&a_save).unwrap();

        let mut cart = Cartridge::from_bytes(rom).unwrap();
        cart.load_battery_save(&first, 0).unwrap();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        fs::write(
            a_save,
            cart.battery_save(now.as_secs() - 2 * 86400).unwrap(),
        )
        .unwrap();

        step(&mut session.game_mut().unwrap().gb, 60);
        session.switch_to(&a).unwrap();
        let b_saved = fs::read(&b_save).unwrap();
        let gb = &mut session.game_mut().unwrap().gb;
        step(gb, 6);
        assert_eq!(gb.peek(0xa000), 1); // A's RAM, not the fresh cartridge.
        step(gb, 54);
        assert_eq!(gb.cpu_registers().b, 2); // RTC caught up during the switch.

        session.switch_to(&a).unwrap();
        let gb = &mut session.game_mut().unwrap().gb;
        step(gb, 6);
        assert_eq!(gb.peek(0xa000), 2); // Reopening reads the latest, just-flushed save.
        assert_eq!(fs::read(&b_save).unwrap(), b_saved);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn changing_hardware_restarts_the_rom_and_preserves_battery_ram() {
        let dir = directory();
        let path = dir.join("game.gbc");
        let mut rom = fixture::rom();
        rom[0x143] = 0xc0;
        rom[0x14d] = rom[0x14d].wrapping_sub(0xc0);
        fs::write(&path, rom).unwrap();
        let mut session = start(None, None, HardwareModel::Dmg, Boot::Skip, false).unwrap();

        assert!(!session.select_model(Some(HardwareModel::Cgb)).unwrap());
        assert_eq!(session.model(), HardwareModel::Cgb);
        session.switch_to(&path).unwrap();
        let gb = &mut session.game_mut().unwrap().gb;
        step(gb, 60);
        let tick = gb.tick();
        assert!(!session.select_model(Some(HardwareModel::Cgb)).unwrap());
        assert_eq!(session.game_mut().unwrap().gb.tick(), tick);

        assert!(session.select_model(Some(HardwareModel::Dmg)).is_err());
        assert_eq!(session.model(), HardwareModel::Cgb);
        assert_eq!(session.game_mut().unwrap().gb.tick(), tick);
        assert_eq!(session.rom(), Some(path.as_path()));

        assert!(session.select_model(Some(HardwareModel::CgbE)).unwrap());
        let gb = &mut session.game_mut().unwrap().gb;
        assert_eq!(gb.model(), HardwareModel::CgbE);
        assert_eq!(gb.tick(), 0);
        step(gb, 6);
        assert_eq!(gb.peek(0xa000), 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_custom_boot_rom_is_only_used_on_its_launch_model() {
        let dir = directory();
        let path = dir.join("game.gb");
        let boot = dir.join("custom.bin");
        fs::write(&path, fixture::rom()).unwrap();
        fs::write(&boot, [0x76; 256]).unwrap();
        let mut session = start(
            Some(&path),
            None,
            HardwareModel::Dmg,
            Boot::Stock(boot),
            false,
        )
        .unwrap();
        assert_eq!(session.game_mut().unwrap().gb.peek(0), 0x76);
        assert!(session.select_model(Some(HardwareModel::Cgb)).unwrap());
        assert_eq!(session.game_mut().unwrap().gb.model(), HardwareModel::Cgb);
        assert_eq!(session.game_mut().unwrap().gb.peek(0), 0x31);
        assert!(session.select_model(Some(HardwareModel::Dmg)).unwrap());
        assert_eq!(session.game_mut().unwrap().gb.peek(0), 0x76);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn automatic_model_follows_each_rom_until_a_manual_model_is_selected() {
        let dir = directory();
        let dmg = dir.join("monochrome.gbc");
        let cgb = dir.join("color.gb");
        let mut rom = fixture::rom();
        fs::write(&dmg, &rom).unwrap();
        rom[0x143] = 0x80;
        rom[0x14d] = rom[0x14d].wrapping_sub(0x80);
        fs::write(&cgb, rom).unwrap();

        let mut session = Session::new(
            None,
            None,
            None,
            ModelCompatibility::Check,
            Boot::Skip,
            Vec::new(),
            false,
        )
        .unwrap();
        session.switch_to(&cgb).unwrap();
        assert_eq!(session.model(), HardwareModel::Cgb);
        assert_eq!(session.model_selection(), None);
        session.switch_to(&dmg).unwrap();
        assert_eq!(session.model(), HardwareModel::Dmg);
        assert!(!session.select_model(Some(HardwareModel::Dmg)).unwrap());
        session.switch_to(&cgb).unwrap();
        assert_eq!(session.model(), HardwareModel::Dmg);
        assert!(session.select_model(None).unwrap());
        assert_eq!(session.model(), HardwareModel::Cgb);
        session.switch_to(&dmg).unwrap();
        assert_eq!(session.model(), HardwareModel::Dmg);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn forced_model_remains_active_after_reset_and_battery_import() {
        let dir = directory();
        let path = dir.join("color.gb");
        let source = dir.join("import.sav");
        let mut rom = fixture::rom();
        rom[0x143] = 0xc0;
        rom[0x14d] = rom[0x14d].wrapping_sub(0xc0);
        fs::write(&path, rom).unwrap();
        fs::write(&source, vec![0xab; 0x2000]).unwrap();
        let mut session = Session::new(
            Some((&path, load_cartridge(&path).unwrap())),
            None,
            Some(HardwareModel::Dmg),
            ModelCompatibility::IgnoreHeaderRestrictions,
            Boot::Skip,
            Vec::new(),
            false,
        )
        .unwrap();

        assert!(session.reset().unwrap());
        session.import_sav(&source).unwrap();
        assert_eq!(session.model(), HardwareModel::Dmg);
        assert_eq!(
            session.game().unwrap().gb.inspect_cartridge().cgb_flag,
            0xc0
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn launch_boot_without_a_rom_is_tied_to_the_first_successfully_detected_model() {
        let dir = directory();
        let dmg = dir.join("monochrome.gb");
        let cgb = dir.join("color.gb");
        let boot = dir.join("custom.bin");
        let mut rom = fixture::rom();
        fs::write(&dmg, &rom).unwrap();
        rom[0x143] = 0xc0;
        rom[0x14d] = rom[0x14d].wrapping_sub(0xc0);
        fs::write(&cgb, rom).unwrap();
        fs::write(&boot, [0x3c; 2304]).unwrap();
        let mut session = Session::new(
            None,
            None,
            None,
            ModelCompatibility::Check,
            Boot::Stock(boot),
            Vec::new(),
            false,
        )
        .unwrap();

        assert!(session.switch_to(&dmg).is_err());
        assert!(session.game().is_none());
        session.switch_to(&cgb).unwrap();
        assert_eq!(session.model(), HardwareModel::Cgb);
        assert_eq!(session.game().unwrap().gb.peek(0), 0x3c);
        session.switch_to(&dmg).unwrap();
        assert_eq!(session.model(), HardwareModel::Dmg);
        assert!(matches!(session.boot(), Boot::Builtin));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn selecting_a_boot_file_before_opening_a_game_validates_it_for_each_model() {
        let dir = directory();
        let path = dir.join("game.gb");
        let dmg_boot = dir.join("dmg.bin");
        let cgb_boot = dir.join("cgb.bin");
        fs::write(&path, fixture::rom()).unwrap();
        fs::write(&dmg_boot, [0x76; 256]).unwrap();
        fs::write(&cgb_boot, [0x3c; 2304]).unwrap();
        let mut session = start(None, None, HardwareModel::Cgb, Boot::Builtin, false).unwrap();

        let error = session
            .select_boot(Boot::Stock(dmg_boot.clone()))
            .unwrap_err();
        assert!(error.to_string().contains("must be 2304 bytes"));
        assert!(matches!(session.boot(), Boot::Builtin));
        assert!(!session.select_boot(Boot::Stock(cgb_boot.clone())).unwrap());
        assert!(!session.select_model(Some(HardwareModel::Dmg)).unwrap());
        assert!(matches!(session.boot(), Boot::Builtin));
        assert!(!session.select_boot(Boot::Stock(dmg_boot)).unwrap());

        session.switch_to(&path).unwrap();
        assert_eq!(session.game().unwrap().gb.peek(0), 0x76);
        assert!(session.select_model(Some(HardwareModel::Cgb)).unwrap());
        assert!(matches!(session.boot(), Boot::Stock(path) if path == &cgb_boot));
        assert_eq!(session.game().unwrap().gb.peek(0), 0x3c);
        assert!(session.select_model(Some(HardwareModel::CgbE)).unwrap());
        assert!(matches!(session.boot(), Boot::Builtin));
        assert_eq!(session.game().unwrap().gb.peek(0), 0x31);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn changing_boot_restarts_the_game_and_preserves_battery_ram() {
        let dir = directory();
        let path = dir.join("game.gb");
        let boot = dir.join("custom.bin");
        fs::write(&path, fixture::rom()).unwrap();
        let mut image = [0; 256];
        image[..3].copy_from_slice(&[0xc3, 0xfc, 0]); // JP $00FC.
        image[0xfc..].copy_from_slice(&[0x3e, 1, 0xe0, 0x50]);
        fs::write(&boot, image).unwrap();
        let mut session = start(Some(&path), None, HardwareModel::Dmg, Boot::Skip, false).unwrap();
        step(&mut session.game_mut().unwrap().gb, 60);
        let tick = session.game().unwrap().gb.tick();

        assert!(
            session
                .select_boot(Boot::Stock(dir.join("missing.bin")))
                .is_err()
        );
        assert!(matches!(session.boot(), Boot::Skip));
        assert_eq!(session.game().unwrap().gb.tick(), tick);
        assert!(session.select_boot(Boot::Stock(boot)).unwrap());
        let gb = &mut session.game_mut().unwrap().gb;
        assert_eq!(gb.tick(), 0);
        assert_eq!(gb.peek(0), 0xc3);
        for _ in 0..120 {
            if gb.peek(0xff50) & 1 != 0 {
                break;
            }
            step(gb, 1);
        }
        assert_eq!(gb.peek(0xff50), 0xff);
        assert_eq!(gb.cpu_registers().pc, 0x100);
        step(gb, 6);
        assert_eq!(gb.peek(0xa000), 1);
        assert!(session.select_boot(Boot::Builtin).unwrap());
        assert_eq!(session.game().unwrap().gb.peek(0), 0x31);
        assert!(!session.select_boot(Boot::Builtin).unwrap());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_switch_keeps_the_running_game_and_override_only_applies_to_initial_rom() {
        let dir = directory();
        let a = dir.join("a.gb");
        let b = dir.join("b.gb");
        let save = dir.join("custom.srb-save");
        let b_save = dir.join("b.gb.srb-save");
        for path in [&a, &b] {
            fs::write(path, fixture::rom()).unwrap();
        }
        let mut session = start(
            Some(&a),
            Some(save.clone()),
            HardwareModel::Dmg,
            Boot::Skip,
            false,
        )
        .unwrap();
        let gb = &mut session.game_mut().unwrap().gb;
        step(gb, 60);
        let tick = gb.tick();

        fs::create_dir(&save).unwrap(); // Replacing a directory with a save file must fail.
        let error = session.switch_to(&b).unwrap_err().to_string();
        assert!(error.contains("could not write save"));
        assert_eq!(session.game_mut().unwrap().gb.tick(), tick);
        assert!(!b_save.exists());
        fs::remove_dir(&save).unwrap();

        fs::write(&b_save, b"invalid save").unwrap();
        let error = session.switch_to(&b).unwrap_err().to_string();
        assert!(error.contains("could not load save"));
        assert_eq!(session.game_mut().unwrap().gb.tick(), tick);
        assert_eq!(fs::read(&b_save).unwrap(), b"invalid save");

        fs::remove_file(&b_save).unwrap();
        assert!(save.is_file());
        session.switch_to(&b).unwrap();
        let gb = &mut session.game_mut().unwrap().gb;
        step(gb, 6);
        assert_eq!(gb.peek(0xa000), 0); // The custom save was not loaded for B.
        step(gb, 54);
        session.switch_to(&a).unwrap();
        let gb = &mut session.game_mut().unwrap().gb;
        step(gb, 6);
        assert_eq!(gb.peek(0xa000), 1); // A still uses the same override.
        assert!(b_save.is_file());
        assert!(!dir.join("a.gb.srb-save").exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
