// SPDX-License-Identifier: Unlicense

mod game_settings;
mod monochrome_palette;

use std::net::SocketAddr;

use egui::containers::menu::{MenuButton, MenuConfig, SubMenuButton};
use egui_sdl3::egui;
use super_rust_boy_core::{HardwareModel, LinkDevice, RtcTime};

use crate::{
    Boot,
    audio_backend::OutputMix,
    display_filter::{self, DisplayFilter},
    speed::{BASE_RANGE, BOOST_RANGE, NORMAL_SPEED, SpeedSettings},
};

use super::{
    debugger::{MonitorSettings, Step},
    input::Bindings,
    link,
    monochrome::{Palette, Preset},
    settings::PlaybackOverrides,
    vsync,
};

pub(super) const BAR_HEIGHT: u16 = 28;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    OpenRom,
    KeyboardControls,
    ApplyBindings(Bindings),
    TogglePause,
    OpenDebugger,
    DebugStep(Step),
    DebugWrite { address: u16, value: u8 },
    Reset,
    SaveState,
    LoadState,
    ImportSav,
    ConfirmSavImport,
    ExportSav,
    RealTimeRtc(bool),
    EditRtc,
    OpenCheats,
    ApplyCheats,
    ImportCheats,
    CloseCheats,
    DiscardCheats,
    ApplyRtc(RtcTime),
    ImportCameraPng,
    ClearCameraInput,
    ChooseWebcam,
    StartWebcam(u32),
    ConfirmQuit,
    DismissModal,
    AudioMix(OutputMix),
    AudioMonitor(MonitorSettings),
    Select(Option<HardwareModel>),
    BuiltinBoot,
    ChooseBootFile,
    SgbBorder(bool),
    DisplayFilter(DisplayFilter),
    MonochromePalette(Palette),
    VSync(vsync::Mode),
    Speed(SpeedSettings),
    GameSettings(PlaybackOverrides),
    LinkDevice(LinkDevice),
    OpenLink(link::Kind, link::Direction),
    StartLink(link::Kind, link::Direction, SocketAddr),
    DisconnectLink,
    SavePrinterPng,
    ClearPrinterPaper,
}

#[derive(Clone, Copy)]
pub(super) struct State<'a> {
    pub(super) model: HardwareModel,
    pub(super) model_selection: Option<HardwareModel>,
    pub(super) boot: &'a Boot,
    pub(super) sgb_border: bool,
    pub(super) has_game: bool,
    pub(super) has_rtc: bool,
    pub(super) supports_sav: bool,
    pub(super) has_camera: bool,
    pub(super) webcam: Option<(&'a str, bool)>,
    pub(super) real_time_rtc: bool,
    pub(super) paused: bool,
    pub(super) audio: Option<OutputMix>,
    pub(super) filter: DisplayFilter,
    pub(super) monochrome_palette: Palette,
    pub(super) vsync: vsync::Mode,
    pub(super) speed: SpeedSettings,
    pub(super) game_settings: Option<PlaybackOverrides>,
    pub(super) launch: PlaybackOverrides,
    pub(super) effective_speed: u16,
    pub(super) link_device: LinkDevice,
    pub(super) network_link: link::Status,
    pub(super) network_kind: link::Kind,
    pub(super) has_infrared: bool,
    pub(super) printer_rows: usize,
}

const MODELS: &[(HardwareModel, &str, &str)] = &[
    (HardwareModel::Dmg, "DMG", "DMG (Game Boy)"),
    (HardwareModel::Dmg0, "DMG0", "DMG 0"),
    (HardwareModel::DmgB, "DMG-B", "DMG B"),
    (HardwareModel::Mgb, "MGB", "MGB (Pocket)"),
    (HardwareModel::Mgl, "MGL", "MGL (Light)"),
    (HardwareModel::Sgb, "SGB", "Super Game Boy"),
    (HardwareModel::Sgb2, "SGB2", "Super Game Boy 2"),
    (HardwareModel::Cgb, "CGB", "CGB (Color)"),
    (HardwareModel::Cgb0, "CGB0", "CGB 0"),
    (HardwareModel::CgbB, "CGB-B", "CGB B"),
    (HardwareModel::CgbC, "CGB-C", "CGB C"),
    (HardwareModel::CgbD, "CGB-D", "CGB D"),
    (HardwareModel::CgbE, "CGB-E", "CGB E"),
];

pub(super) fn show(ui: &mut egui::Ui, state: State<'_>, action: &mut Option<Action>) {
    let State {
        model,
        model_selection,
        boot,
        mut sgb_border,
        has_game,
        has_rtc,
        supports_sav,
        has_camera,
        webcam,
        mut real_time_rtc,
        paused,
        audio,
        filter,
        monochrome_palette,
        vsync,
        speed,
        game_settings,
        launch,
        effective_speed,
        link_device,
        network_link,
        network_kind,
        has_infrared,
        printer_rows,
    } = state;
    let code = MODELS
        .iter()
        .find_map(|&(entry, code, _)| (model == entry).then_some(code))
        .unwrap_or("?");
    egui::Panel::top("game-menu")
        .exact_size(f32::from(BAR_HEIGHT))
        .show_inside(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("Game", |ui| {
                    let (open, reset) = if cfg!(target_os = "macos") {
                        ("Cmd+O", "Cmd+R")
                    } else {
                        ("Ctrl+O", "Ctrl+R")
                    };
                    if ui
                        .add(egui::Button::new("Open ROM…").shortcut_text(open))
                        .clicked()
                    {
                        *action = Some(Action::OpenRom);
                        ui.close();
                    }

                    if ui
                        .add_enabled(
                            has_game,
                            egui::Button::new(if paused { "Resume" } else { "Pause" })
                                .shortcut_text("P"),
                        )
                        .clicked()
                    {
                        *action = Some(Action::TogglePause);
                        ui.close();
                    }

                    if ui
                        .add_enabled(has_game, egui::Button::new("Reset").shortcut_text(reset))
                        .clicked()
                    {
                        *action = Some(Action::Reset);
                        ui.close();
                    }

                    ui.separator();
                    for (label, choice) in [
                        ("Save State", Action::SaveState),
                        ("Load State", Action::LoadState),
                    ] {
                        if ui.add_enabled(has_game, egui::Button::new(label)).clicked() {
                            *action = Some(choice);
                            ui.close();
                        }
                    }

                    for (label, choice) in [
                        ("Import Save…", Action::ImportSav),
                        ("Export Save…", Action::ExportSav),
                    ] {
                        if ui
                            .add_enabled(supports_sav, egui::Button::new(label))
                            .clicked()
                        {
                            *action = Some(choice);
                            ui.close();
                        }
                    }

                    if ui
                        .add_enabled(has_game, egui::Button::new("Cheats…"))
                        .clicked()
                    {
                        *action = Some(Action::OpenCheats);
                        ui.close();
                    }
                    ui.add_enabled_ui(game_settings.is_some(), |ui| {
                        SubMenuButton::new("Game Settings")
                            .config(
                                MenuConfig::new()
                                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside),
                            )
                            .ui(ui, |ui| {
                                if let Some(settings) = game_settings {
                                    game_settings::show(
                                        ui, settings, speed, filter, launch, action,
                                    );
                                }
                            });
                    });

                    if has_camera {
                        for (label, choice) in [
                            ("Import Camera PNG…", Action::ImportCameraPng),
                            if webcam.is_some() {
                                ("Stop Webcam", Action::ClearCameraInput)
                            } else {
                                ("Clear Camera Input", Action::ClearCameraInput)
                            },
                        ] {
                            if ui.button(label).clicked() {
                                *action = Some(choice);
                                ui.close();
                            }
                        }
                        if webcam.is_none() && ui.button("Choose Webcam…").clicked() {
                            *action = Some(Action::ChooseWebcam);
                            ui.close();
                        }
                    }

                    if ui
                        .add_enabled(has_rtc, egui::Button::new("Adjust Cartridge Clock…"))
                        .clicked()
                    {
                        *action = Some(Action::EditRtc);
                        ui.close();
                    }

                    if ui
                        .add_enabled(
                            has_rtc,
                            egui::Checkbox::new(&mut real_time_rtc, "Real-time RTC"),
                        )
                        .on_hover_text("Keep the cartridge clock independent of emulation speed.")
                        .changed()
                    {
                        *action = Some(Action::RealTimeRtc(real_time_rtc));
                        ui.close();
                    }

                    ui.separator();
                    if ui.button("Keyboard Controls…").clicked() {
                        *action = Some(Action::KeyboardControls);
                        ui.close();
                    }

                    ui.menu_button("Hardware model", |ui| {
                        if ui.radio(model_selection.is_none(), "Automatic").clicked() {
                            *action = Some(Action::Select(None));
                            ui.close_kind(egui::UiKind::Menu);
                        }
                        for &(choice, _, label) in MODELS {
                            if ui.radio(model_selection == Some(choice), label).clicked() {
                                *action = Some(Action::Select(Some(choice)));
                                ui.close_kind(egui::UiKind::Menu);
                            }
                        }
                    });
                    ui.menu_button("Boot ROM", |ui| {
                        if ui
                            .radio(matches!(boot, Boot::Builtin), "Built-in")
                            .clicked()
                        {
                            *action = Some(Action::BuiltinBoot);
                            ui.close_kind(egui::UiKind::Menu);
                        }
                        if ui
                            .radio(matches!(boot, Boot::Stock(_)), "Choose file…")
                            .clicked()
                        {
                            *action = Some(Action::ChooseBootFile);
                            ui.close_kind(egui::UiKind::Menu);
                        }
                        match boot {
                            Boot::Stock(path) => {
                                let name = path
                                    .file_name()
                                    .unwrap_or(path.as_os_str())
                                    .to_string_lossy();
                                ui.label(name).on_hover_text(path.display().to_string());
                            }
                            Boot::Skip => {
                                ui.label("Currently skipping boot (command line)");
                            }
                            Boot::Builtin => {}
                        }
                    });

                    if !matches!(model, HardwareModel::Sgb | HardwareModel::Sgb2)
                        && ui
                            .checkbox(&mut sgb_border, "SGB border at handheld speed")
                            .changed()
                    {
                        *action = Some(Action::SgbBorder(sgb_border));
                        ui.close();
                    }
                });

                ui.menu_button("Link Port", |ui| {
                    for (device, label) in [
                        (LinkDevice::Disconnected, "Disconnected"),
                        (LinkDevice::GameBoyPrinter, "Game Boy Printer"),
                    ] {
                        if ui
                            .radio(
                                (network_link == link::Status::Disconnected
                                    || network_kind == link::Kind::Infrared)
                                    && link_device == device,
                                label,
                            )
                            .clicked()
                        {
                            *action = Some(Action::LinkDevice(device));
                            ui.close();
                        }
                    }

                    ui.separator();
                    ui.label(network_link.label(network_kind));
                    if network_link == link::Status::Disconnected {
                        for (label, kind, direction, enabled) in [
                            (
                                "Listen for BGB…",
                                link::Kind::Cable,
                                link::Direction::Listen,
                                has_game,
                            ),
                            (
                                "Connect to BGB…",
                                link::Kind::Cable,
                                link::Direction::Connect,
                                has_game,
                            ),
                            (
                                "Listen for Infrared…",
                                link::Kind::Infrared,
                                link::Direction::Listen,
                                has_infrared,
                            ),
                            (
                                "Connect via Infrared…",
                                link::Kind::Infrared,
                                link::Direction::Connect,
                                has_infrared,
                            ),
                        ] {
                            if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                                *action = Some(Action::OpenLink(kind, direction));
                                ui.close();
                            }
                        }
                    } else if ui.button("Disconnect Network Link").clicked() {
                        *action = Some(Action::DisconnectLink);
                        ui.close();
                    }

                    ui.separator();
                    ui.label(if printer_rows == 0 {
                        "No printed paper".to_owned()
                    } else {
                        format!("Printer feed · {printer_rows} rows")
                    });

                    for (label, choice) in [
                        ("Save Print as PNG…", Action::SavePrinterPng),
                        ("Clear Printer Feed", Action::ClearPrinterPaper),
                    ] {
                        if ui
                            .add_enabled(printer_rows != 0, egui::Button::new(label))
                            .clicked()
                        {
                            *action = Some(choice);
                            ui.close();
                        }
                    }
                });

                MenuButton::new("Speed")
                    .config(
                        MenuConfig::new()
                            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside),
                    )
                    .ui(ui, |ui| speed_menu(ui, speed, effective_speed, action));

                ui.menu_button("Display", |ui| {
                    ui.label("Global display filter");
                    for &(choice, _, label) in display_filter::CHOICES {
                        if ui.radio(choice == filter, label).clicked() {
                            *action = Some(Action::DisplayFilter(choice));
                            ui.close();
                        }
                    }
                    ui.separator();
                    SubMenuButton::new("Monochrome palette")
                        .config(
                            MenuConfig::new()
                                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside),
                        )
                        .ui(ui, |ui| {
                            monochrome_palette::show(ui, monochrome_palette, action)
                        });
                    ui.separator();
                    ui.label("VSync");
                    for (choice, _, label) in vsync::Mode::CHOICES {
                        if ui.radio(choice == vsync, label).clicked() {
                            *action = Some(Action::VSync(choice));
                            ui.close();
                        }
                    }
                });

                ui.add_enabled_ui(audio.is_some(), |ui| {
                    MenuButton::new("Audio")
                        .config(
                            MenuConfig::new()
                                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside),
                        )
                        .ui(ui, |ui| {
                            if let Some(mut mix) = audio {
                                let volume = ui
                                    .add(
                                        egui::Slider::new(&mut mix.volume, 0..=100)
                                            .text("Volume")
                                            .suffix("%"),
                                    )
                                    .changed();
                                let mono = ui.checkbox(&mut mix.mono, "Mono").changed();
                                if volume || mono {
                                    *action = Some(Action::AudioMix(mix));
                                }
                            }
                        });
                });

                if ui.button("Debugger").clicked() {
                    *action = Some(Action::OpenDebugger);
                }

                ui.separator();
                ui.label(format!("Model: {code}"));
                if let Some((name, live)) = webcam {
                    ui.strong(if live { "Webcam on" } else { "Webcam pending" })
                        .on_hover_text(name);
                }

                if effective_speed != NORMAL_SPEED {
                    ui.label(format!("{effective_speed}%"));
                }

                if paused {
                    ui.strong("Paused");
                }
            });
        });
}

fn speed_menu(
    ui: &mut egui::Ui,
    mut speed: SpeedSettings,
    effective: u16,
    action: &mut Option<Action>,
) {
    let original = speed;
    ui.label(format!(
        "Global speed settings · Current speed: {effective}%"
    ));
    ui.horizontal(|ui| {
        ui.label("Base speed");
        ui.add(
            egui::DragValue::new(&mut speed.base)
                .range(BASE_RANGE)
                .suffix("%"),
        );
        if ui.small_button("Reset to 100%").clicked() {
            speed.base = NORMAL_SPEED;
        }
    });

    ui.small("While playing, − and + adjust this game's speed. Hold Space to boost.");
    ui.separator();
    ui.horizontal(|ui| {
        ui.label("Boost speed");
        ui.add(
            egui::DragValue::new(&mut speed.boost)
                .range(BOOST_RANGE)
                .suffix("%"),
        );
    });
    ui.horizontal(|ui| {
        ui.label("Boost time limit");
        ui.add(
            egui::DragValue::new(&mut speed.boost_ms)
                .speed(25)
                .suffix(" ms"),
        );
    });
    ui.small("0 ms means boost until Space is released.");
    if speed != original {
        *action = Some(Action::Speed(speed));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_menu_selects_a_filter_independently_of_hardware_model() {
        let action = menu_item(
            "Display",
            "Game Boy Light (backlit)",
            SpeedSettings::default(),
            0,
            false,
        );
        assert_eq!(action, Some(Action::DisplayFilter(DisplayFilter::Mgl)));
    }

    #[test]
    fn monochrome_palette_menu_selects_presets_and_custom() {
        for (label, preset) in [
            ("Pokémon Red-inspired", Preset::Red),
            ("Pokémon Blue-inspired", Preset::Blue),
            ("Custom", Preset::Custom),
        ] {
            assert_eq!(
                menu_item(
                    "Display > Monochrome palette",
                    label,
                    SpeedSettings::default(),
                    0,
                    false
                ),
                Some(Action::MonochromePalette(Palette {
                    preset,
                    ..Palette::default()
                }))
            );
        }
    }

    #[test]
    fn display_menu_can_opt_into_fixed_refresh_or_native_cadence() {
        for (label, mode) in [
            ("Match fixed refresh", vsync::Mode::Match),
            ("Native cadence (VRR)", vsync::Mode::Native),
        ] {
            assert_eq!(
                menu_item("Display", label, SpeedSettings::default(), 0, false),
                Some(Action::VSync(mode))
            );
        }
    }

    #[test]
    fn speed_menu_can_reset_base_without_overwriting_boost_settings() {
        let mut settings = SpeedSettings {
            base: 75,
            boost: 450,
            boost_ms: 1500,
        };
        let action = menu_item("Speed", "Reset to 100%", settings, 0, false);
        settings.base = NORMAL_SPEED;
        assert_eq!(action, Some(Action::Speed(settings)));
    }

    #[test]
    fn game_settings_menu_creates_only_the_override_the_user_selects() {
        let speed = SpeedSettings::default();
        for (label, expected) in [
            (
                "Use global base speed",
                PlaybackOverrides {
                    base: Some(speed.base),
                    ..PlaybackOverrides::default()
                },
            ),
            (
                "None (sharp pixels)",
                PlaybackOverrides {
                    filter: Some(DisplayFilter::None),
                    ..PlaybackOverrides::default()
                },
            ),
        ] {
            assert_eq!(
                menu_item("Game > Game Settings", label, speed, 0, false),
                Some(Action::GameSettings(expected))
            );
        }
    }

    #[test]
    fn link_port_menu_connects_the_printer_and_exports_only_when_paper_exists() {
        let speed = SpeedSettings::default();
        assert_eq!(
            menu_item("Link Port", "Game Boy Printer", speed, 0, false),
            Some(Action::LinkDevice(LinkDevice::GameBoyPrinter))
        );
        assert_eq!(
            menu_item("Link Port", "Save Print as PNG…", speed, 0, false),
            None
        );
        assert_eq!(
            menu_item("Link Port", "Save Print as PNG…", speed, 40, false),
            Some(Action::SavePrinterPng)
        );
    }

    #[test]
    fn link_port_menu_offers_infrared_only_with_an_available_port() {
        for (label, direction) in [
            ("Listen for Infrared…", link::Direction::Listen),
            ("Connect via Infrared…", link::Direction::Connect),
        ] {
            for available in [false, true] {
                assert_eq!(
                    click_menu_item(
                        "Link Port",
                        label,
                        SpeedSettings::default(),
                        0,
                        false,
                        available,
                        false
                    ),
                    available.then_some(Action::OpenLink(link::Kind::Infrared, direction)),
                );
            }
        }
    }

    #[test]
    fn cartridge_clock_editor_requires_an_rtc() {
        for (has_rtc, expected) in [(false, None), (true, Some(Action::EditRtc))] {
            assert_eq!(
                menu_item(
                    "Game",
                    "Adjust Cartridge Clock…",
                    SpeedSettings::default(),
                    0,
                    has_rtc
                ),
                expected
            );
        }
    }

    #[test]
    fn real_time_rtc_is_opt_in_and_requires_an_rtc() {
        let speed = SpeedSettings::default();
        assert_eq!(menu_item("Game", "Real-time RTC", speed, 0, false), None);
        assert_eq!(
            menu_item("Game", "Real-time RTC", speed, 0, true),
            Some(Action::RealTimeRtc(true))
        );
    }

    #[test]
    fn game_menu_opens_keyboard_controls() {
        assert_eq!(
            menu_item(
                "Game",
                "Keyboard Controls…",
                SpeedSettings::default(),
                0,
                false
            ),
            Some(Action::KeyboardControls),
        );
    }

    #[test]
    fn game_menu_opens_the_cheat_editor() {
        assert_eq!(
            menu_item("Game", "Cheats…", SpeedSettings::default(), 0, false),
            Some(Action::OpenCheats)
        );
    }

    #[test]
    fn game_menu_offers_camera_sources_and_clear() {
        for (label, action) in [
            ("Import Camera PNG…", Action::ImportCameraPng),
            ("Clear Camera Input", Action::ClearCameraInput),
            ("Choose Webcam…", Action::ChooseWebcam),
        ] {
            assert_eq!(
                click_menu_item(
                    "Game",
                    label,
                    SpeedSettings::default(),
                    0,
                    false,
                    false,
                    true
                ),
                Some(action)
            );
        }
    }

    fn menu_item(
        menu: &str,
        item: &str,
        speed: SpeedSettings,
        printer_rows: usize,
        has_rtc: bool,
    ) -> Option<Action> {
        click_menu_item(menu, item, speed, printer_rows, has_rtc, false, false)
    }

    fn click_menu_item(
        menu: &str,
        item: &str,
        speed: SpeedSettings,
        printer_rows: usize,
        has_rtc: bool,
        has_infrared: bool,
        has_camera: bool,
    ) -> Option<Action> {
        let ctx = egui::Context::default();
        let frame = |events| {
            let mut action = None;
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(640., 560.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    show(
                        ui,
                        State {
                            model: HardwareModel::Cgb,
                            model_selection: Some(HardwareModel::Cgb),
                            boot: &Boot::Builtin,
                            sgb_border: false,
                            has_game: true,
                            supports_sav: true,
                            has_rtc,
                            has_camera,
                            webcam: None,
                            real_time_rtc: false,
                            paused: true,
                            audio: None,
                            filter: DisplayFilter::None,
                            monochrome_palette: Palette::default(),
                            vsync: vsync::Mode::Off,
                            speed,
                            game_settings: Some(PlaybackOverrides::default()),
                            launch: PlaybackOverrides::default(),
                            effective_speed: speed.base,
                            link_device: LinkDevice::Disconnected,
                            network_link: link::Status::Disconnected,
                            network_kind: link::Kind::Cable,
                            has_infrared,
                            printer_rows,
                        },
                        &mut action,
                    );
                },
            );
            (output, action)
        };
        let position = |output: &egui::FullOutput, label: &str| {
            output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + text.galley.rect.center().to_vec2())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing menu label {label}"))
        };
        let click = |pos| {
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(vec![egui::Event::PointerMoved(pos), button(true)]);
            frame(vec![button(false)])
        };
        frame(vec![]);
        for (index, parent) in menu.split(" > ").enumerate() {
            let (output, _) = frame(vec![]);
            let pos = position(&output, parent);
            if index == 0 {
                click(pos);
            } else {
                frame(vec![egui::Event::PointerMoved(pos)]);
            }
        }
        let (output, _) = frame(vec![]);
        click(position(&output, item)).1
    }
}
