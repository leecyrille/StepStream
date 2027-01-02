//! The window: pick the card, type in the Wi-Fi, one button.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use eframe::egui::{self, Color32, RichText};

use crate::disks::{self, Card, Disk};
use crate::package::Package;
use crate::settings::{fill_in, COUNTRIES};
use crate::write::{write_card, Step};

const PINK: Color32 = Color32::from_rgb(0xd6, 0x00, 0x7f);
const SOFT: Color32 = Color32::from_rgb(0xbd, 0xbd, 0xbd);
const GOOD: Color32 = Color32::from_rgb(0xa6, 0xe6, 0x4a);
const BAD: Color32 = Color32::from_rgb(0xff, 0x7a, 0x7a);
const LOGO: &[u8] = include_bytes!("../../../brand/out/StepStream-logo.png");

const STARTS: &[(&str, &str)] = &[
    ("kiosk", "Arcade: everyone is a guest"),
    ("home", "Home: profiles and settings"),
];
const PADS: &[(&str, &str)] = &[("all", "As many as are plugged in"), ("1", "1"), ("2", "2")];
const SOUNDS: &[(&str, &str)] = &[
    ("auto", "Automatic"),
    ("hdmi", "HDMI"),
    ("headphones", "Headphone socket"),
    ("usb", "USB sound card"),
];

enum News {
    At(Step, f32),
    End(Result<()>),
}

enum State {
    Ready,
    /// "Everything on this card will be erased."
    Asking,
    Working {
        news: Receiver<News>,
        stop: Arc<AtomicBool>,
        step: Step,
        part: f32,
        since: Instant,
    },
    Done,
    Failed(String),
}

struct Window {
    package: Result<Arc<Package>, String>,
    logo: Option<egui::TextureHandle>,
    cards: Vec<Disk>,
    lists: Receiver<Vec<Disk>>,
    picked: Option<Disk>,
    wifi: Option<Receiver<Result<(String, String)>>>,
    wifi_problem: String,
    name: String,
    password: String,
    show_password: bool,
    country: &'static str,
    start: &'static str,
    pads: &'static str,
    sound: &'static str,
    /// Microsoft's wireless adapter: its firmware is under Microsoft's terms.
    dongle: bool,
    /// "More options" is just opening or closing.
    opening: bool,
    state: State,
}

pub fn open(package: Result<Package>) {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("StepStream Card Maker")
        .with_inner_size([560.0, 710.0])
        .with_resizable(false)
        .with_maximize_button(false);
    let icon = include_bytes!("../../../brand/out/icons/StepStream-favicon-1024.png");
    if let Some((size, rgba)) = picture(icon) {
        viewport = viewport.with_icon(egui::IconData {
            rgba,
            width: size[0] as u32,
            height: size[1] as u32,
        });
    }
    let options = eframe::NativeOptions {
        viewport,
        centered: true,
        ..Default::default()
    };
    let ran = eframe::run_native(
        "StepStream Card Maker",
        options,
        Box::new(|cc| Ok(Box::new(Window::new(&cc.egui_ctx, package)))),
    );
    if let Err(e) = ran {
        sorry(&format!(
            "The window could not be opened on this computer.\n\n{e}\n\nRaspberry Pi Imager and the card image file do the same job."
        ));
        std::process::exit(1);
    }
}

/// Says it without our own window.
#[cfg(windows)]
fn sorry(text: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging as w;
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (text, title) = (wide(text), wide("StepStream Card Maker"));
    unsafe {
        w::MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            w::MB_ICONERROR,
        )
    };
}

#[cfg(not(windows))]
fn sorry(text: &str) {
    eprintln!("{text}");
}

/// Opens the licences of what is in this program in the text editor. Those of
/// the card's system are on the card.
fn show_licences() {
    let text = concat!(
        include_str!("../../../LICENSE"),
        "\n\n",
        include_str!("../../../NOTICE"),
        "\n\n",
        include_str!("../../../THIRD-PARTY-LICENSES.txt")
    );
    let file = std::env::temp_dir().join("StepStream Card Maker licences.txt");
    if std::fs::write(&file, text).is_ok() {
        let editor = if cfg!(windows) {
            "notepad.exe"
        } else {
            "xdg-open"
        };
        let _ = std::process::Command::new(editor).arg(file).spawn();
    }
}

/// A PNG as RGBA.
fn picture(bytes: &[u8]) -> Option<([usize; 2], Vec<u8>)> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    let mut reader = decoder.read_info().ok()?;
    let mut out = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut out).ok()?;
    out.truncate(info.buffer_size());
    (info.color_type == png::ColorType::Rgba)
        .then_some(([info.width as usize, info.height as usize], out))
}

fn look(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::empty();
    let inter = include_bytes!("../../../brand/fonts/Inter-Medium.otf").as_slice();
    let inter_bold = include_bytes!("../../../brand/fonts/Inter-Bold.otf").as_slice();
    for (name, bytes, families) in [
        (
            "inter",
            inter,
            vec![egui::FontFamily::Proportional, egui::FontFamily::Monospace],
        ),
        (
            "inter-bold",
            inter_bold,
            vec![egui::FontFamily::Name("bold".into())],
        ),
    ] {
        let data = egui::FontData::from_static(bytes);
        fonts.font_data.insert(name.into(), Arc::new(data));
        for family in families {
            fonts.families.insert(family, vec![name.into()]);
        }
    }
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        use egui::{FontId, TextStyle};
        style.text_styles = [
            (TextStyle::Body, FontId::proportional(16.0)),
            (TextStyle::Button, FontId::proportional(16.0)),
            (TextStyle::Small, FontId::proportional(14.0)),
            (TextStyle::Monospace, FontId::monospace(15.0)),
            (
                TextStyle::Heading,
                FontId::new(22.0, egui::FontFamily::Name("bold".into())),
            ),
        ]
        .into();
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 8.0);
        style.spacing.interact_size.y = 36.0;
        let v = &mut style.visuals;
        v.panel_fill = Color32::from_rgb(0x0b, 0x0b, 0x0b);
        v.window_fill = Color32::from_rgb(0x16, 0x16, 0x16);
        v.extreme_bg_color = Color32::from_rgb(0x1c, 0x1c, 0x1c);
        v.override_text_color = Some(Color32::WHITE);
        v.selection.bg_fill = PINK;
        v.hyperlink_color = Color32::from_rgb(0xff, 0x6c, 0xbd);
        let line = egui::Stroke::new(1.0, Color32::from_rgb(0x6b, 0x6b, 0x6b));
        for w in [
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.bg_stroke = line;
            w.corner_radius = 6.into();
        }
        v.widgets.inactive.weak_bg_fill = Color32::from_rgb(0x16, 0x16, 0x16);
        v.widgets.hovered.bg_stroke.color = Color32::WHITE;
    });
}

fn bold(text: &str, size: f32) -> RichText {
    RichText::new(text).font(egui::FontId::new(
        size,
        egui::FontFamily::Name("bold".into()),
    ))
}

fn choice(
    ui: &mut egui::Ui,
    id: &str,
    now: &mut &'static str,
    all: &[(&'static str, &'static str)],
) {
    let text = all.iter().find(|(v, _)| v == now).map_or("", |(_, t)| *t);
    egui::ComboBox::from_id_salt(id)
        .width(300.0)
        .selected_text(text)
        .show_ui(ui, |ui| {
            for (value, text) in all {
                ui.selectable_value(now, value, *text);
            }
        });
}

impl Window {
    fn new(ctx: &egui::Context, package: Result<Package>) -> Self {
        look(ctx);
        let (send, lists) = channel();
        let again = ctx.clone();
        // Some card readers take seconds to answer.
        std::thread::spawn(move || {
            while send.send(disks::list()).is_ok() {
                again.request_repaint();
                std::thread::sleep(Duration::from_secs(2));
            }
        });
        let region = disks::region().unwrap_or_default();
        Self {
            package: package.map(Arc::new).map_err(|e| format!("{e:#}")),
            logo: picture(LOGO).map(|(size, rgba)| {
                let image = egui::ColorImage::from_rgba_unmultiplied(size, &rgba);
                ctx.load_texture(
                    "logo",
                    image,
                    egui::TextureOptions::LINEAR
                        .with_mipmap_mode(Some(egui::TextureFilter::Linear)),
                )
            }),
            cards: Vec::new(),
            lists,
            picked: None,
            wifi: None,
            wifi_problem: String::new(),
            name: String::new(),
            password: String::new(),
            show_password: false,
            country: COUNTRIES
                .iter()
                .find(|(c, _)| *c == region)
                .map_or("US", |(c, _)| c),
            start: "kiosk",
            pads: "all",
            sound: "auto",
            dongle: false,
            opening: false,
            state: State::Ready,
        }
    }

    fn news(&mut self) {
        // While a card is being written its drives are gone: the list waits.
        let busy = matches!(self.state, State::Working { .. });
        while let Ok(cards) = self.lists.try_recv() {
            if busy || cards == self.cards {
                continue;
            }
            self.picked = self.picked.take().filter(|p| cards.contains(p));
            // The only card is the one.
            if let (None, [only]) = (&self.picked, &cards[..]) {
                self.picked = Some(only.clone());
            }
            if matches!(self.state, State::Asking) {
                self.state = State::Ready;
            }
            self.cards = cards;
        }
        if let Some(answer) = self.wifi.as_ref().and_then(|w| w.try_recv().ok()) {
            self.wifi = None;
            match answer {
                Ok((name, password)) => (self.name, self.password) = (name, password),
                Err(e) => self.wifi_problem = format!("{e:#}"),
            }
        }
        let mut end = None;
        if let State::Working {
            news, step, part, ..
        } = &mut self.state
        {
            while let Ok(n) = news.try_recv() {
                match n {
                    News::At(s, p) => (*step, *part) = (s, p),
                    News::End(r) => end = Some(r),
                }
            }
        }
        match end {
            Some(Ok(())) => self.state = State::Done,
            Some(Err(e)) => self.state = State::Failed(format!("{e:#}")),
            None => {}
        }
    }

    fn begin(&mut self, ctx: &egui::Context) {
        let (Some(disk), Ok(package)) = (self.picked.clone(), self.package.clone()) else {
            return;
        };
        let values = [
            ("wifi_name", self.name.trim().to_string()),
            ("wifi_password", self.password.clone()),
            ("wifi_country", self.country.to_string()),
            ("start", self.start.to_string()),
            ("pads", self.pads.to_string()),
            ("sound", self.sound.to_string()),
            ("xbox_dongle", if self.dongle { "yes" } else { "no" }.into()),
        ];
        let (send, news) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (stopped, ctx) = (stop.clone(), ctx.clone());
        std::thread::spawn(move || {
            let work = || -> Result<()> {
                let values: Vec<(&str, &str)> =
                    values.iter().map(|(k, v)| (*k, v.as_str())).collect();
                let text = fill_in(&package.settings()?, &values)?;
                let mut card = Card::open(disk.number, disk.size)?;
                write_card(&package, &text, &mut card, &stopped, |step, part| {
                    let _ = send.send(News::At(step, part));
                    ctx.request_repaint();
                })?;
                card.eject();
                Ok(())
            };
            let _ = send.send(News::End(work()));
            ctx.request_repaint();
        });
        self.state = State::Working {
            news,
            stop,
            step: Step::Writing,
            part: 0.0,
            since: Instant::now(),
        };
    }

    fn form(&mut self, ui: &mut egui::Ui) {
        ui.label(bold("1. SD card", 17.0));
        let text = match (&self.picked, self.cards.len()) {
            (Some(card), _) => card.name(),
            (None, 0) => "Put a card into this computer (4 GB or more)".into(),
            (None, _) => "Pick the card".into(),
        };
        egui::ComboBox::from_id_salt("card")
            .width(ui.available_width())
            .truncate()
            .selected_text(text)
            .show_ui(ui, |ui| {
                for card in &self.cards {
                    ui.selectable_value(&mut self.picked, Some(card.clone()), card.name());
                }
                if self.cards.is_empty() {
                    ui.label("No card found");
                }
            });
        ui.add_space(10.0);

        ui.label(bold("2. Wi-Fi", 17.0));
        ui.label(
            RichText::new(
                "Leave it empty if the Pi has a network cable. It goes only onto the card.",
            )
            .color(SOFT)
            .small(),
        );
        egui::Grid::new("wifi")
            .num_columns(2)
            .spacing([16.0, 8.0])
            .show(ui, |ui| {
                ui.label("Name");
                ui.add(
                    egui::TextEdit::singleline(&mut self.name)
                        .desired_width(300.0)
                        .margin(egui::vec2(10.0, 8.0)),
                );
                ui.end_row();
                ui.label("Password");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.password)
                            .password(!self.show_password)
                            .desired_width(300.0)
                            .margin(egui::vec2(10.0, 8.0)),
                    );
                    ui.checkbox(&mut self.show_password, "Show");
                });
                ui.end_row();
                ui.label("Country");
                choice(ui, "country", &mut self.country, COUNTRIES);
                ui.end_row();
            });
        ui.horizontal(|ui| {
            let asking = self.wifi.is_some();
            if ui
                .add_enabled(!asking, egui::Button::new("Use this computer's Wi-Fi"))
                .clicked()
            {
                let (send, answer) = channel();
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    let _ = send.send(disks::home_wifi());
                    ctx.request_repaint();
                });
                self.wifi = Some(answer);
                self.wifi_problem.clear();
            }
            ui.label(RichText::new(&self.wifi_problem).color(BAD).small());
        });
        ui.add_space(6.0);
        let more = egui::CollapsingHeader::new("More options").show(ui, |ui| {
            egui::Grid::new("more")
                .num_columns(2)
                .spacing([16.0, 8.0])
                .show(ui, |ui| {
                    for (name, now, all) in [
                        ("When it starts", &mut self.start, STARTS),
                        ("Dance pads", &mut self.pads, PADS),
                        ("Sound", &mut self.sound, SOUNDS),
                    ] {
                        ui.label(name);
                        choice(ui, name, now, all);
                        ui.end_row();
                    }
                });
            ui.checkbox(
                &mut self.dongle,
                "I have Microsoft's wireless adapter for Xbox One and Series",
            );
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let small = |text: &str| RichText::new(text).small();
                ui.label(
                    small("The Pi then downloads its firmware from Microsoft, under ").color(SOFT),
                );
                ui.hyperlink_to(
                    small("Microsoft's terms of use"),
                    "https://www.microsoft.com/legal/terms-of-use",
                );
                ui.label(small(".").color(SOFT));
            });
        });
        self.opening =
            more.header_response.clicked() || (more.openness > 0.0 && more.openness < 1.0);
        ui.add_space(4.0);
    }

    fn main_button(ui: &mut egui::Ui, text: &str, enabled: bool) -> bool {
        let button = egui::Button::new(bold(text, 18.0)).fill(if enabled {
            PINK
        } else {
            Color32::from_rgb(0x24, 0x24, 0x24)
        });
        let size = egui::vec2(ui.available_width(), 50.0);
        ui.add_enabled_ui(enabled, |ui| ui.add_sized(size, button).clicked())
            .inner
    }

    fn action(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mut next = None;
        match &self.state {
            State::Ready | State::Failed(_) => {
                if let State::Failed(problem) = &self.state {
                    ui.label(RichText::new(problem).color(BAD));
                }
                if Self::main_button(ui, "Make the card", self.picked.is_some()) {
                    next = Some(State::Asking);
                }
            }
            State::Asking => {
                let name = self
                    .picked
                    .as_ref()
                    .map(Disk::short_name)
                    .unwrap_or_default();
                ui.label(RichText::new(format!("This erases everything on {name}.")).color(BAD));
                if Self::main_button(ui, "Erase it and make the card", true) {
                    self.begin(&ctx);
                } else if ui.button("Back").clicked() {
                    next = Some(State::Ready);
                }
            }
            State::Working {
                stop,
                step,
                part,
                since,
                ..
            } => {
                let seconds = since.elapsed().as_secs_f32();
                let (text, whole) = match step {
                    Step::Writing => ("Writing the card", part * 0.6),
                    Step::Checking => ("Checking the card", 0.6 + part * 0.4),
                };
                let left = if whole > 0.05 {
                    let left = seconds / whole - seconds;
                    if left < 60.0 {
                        ", less than a minute left".into()
                    } else {
                        format!(", about {:.0} minutes left", (left / 60.0).ceil())
                    }
                } else {
                    String::new()
                };
                ui.label(format!("{text}{left}"));
                ui.add(
                    egui::ProgressBar::new(whole)
                        .fill(PINK)
                        .desired_height(18.0),
                );
                if stop.load(Ordering::Relaxed) {
                    ui.label("Stopping…");
                } else if ui.button("Stop").clicked() {
                    stop.store(true, Ordering::Relaxed);
                }
                ctx.request_repaint_after(Duration::from_millis(500));
            }
            State::Done => {
                ui.label(bold("The card is ready", 20.0).color(GOOD));
                ui.label("Take it out, put it in the Raspberry Pi 4 and switch on. The first start takes a little longer.");
                ui.add_space(8.0);
                ui.label(bold("Bluetooth controllers", 15.0));
                ui.label("Put the controller into pairing mode in the first three minutes after the Pi is switched on. It pairs by itself, and the Pi remembers it.");
                ui.add_space(8.0);
                ui.label(bold("Power button, if you want one", 15.0));
                ui.label("Connect a push button to pins 5 and 6 of the Pi, the third pair from the end away from the USB sockets. It switches the Pi off and on again.");
                ui.add_space(8.0);
                if ui.button("Make another card").clicked() {
                    next = Some(State::Ready);
                }
            }
        }
        if let Some(next) = next {
            self.state = next;
        }
    }
}

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.news();
        let busy = matches!(self.state, State::Working { .. });
        if busy && ui.ctx().input(|i| i.viewport().close_requested()) {
            // Closing would leave half a card: "Stop" is there for that.
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(24),
            )
            .show(ui, |ui| {
                if let Some(logo) = &self.logo {
                    ui.add(egui::Image::new(logo).max_height(44.0));
                }
                ui.add_space(4.0);
                ui.heading("Make a card for a Raspberry Pi 4");
                if let Err(problem) = &self.package {
                    ui.label(
                        RichText::new(format!(
                            "This program isn't complete: {problem}. Download it again."
                        ))
                        .color(BAD),
                    );
                    return;
                }
                ui.label(RichText::new("Put the card in the Pi, switch on, dance.").color(SOFT));
                ui.add_space(10.0);
                let fixed = busy || matches!(self.state, State::Asking);
                egui::Panel::bottom("about")
                    .frame(egui::Frame::new())
                    .show_separator_line(false)
                    .show(ui, |ui| {
                        let version = self.package.as_ref().map_or("", |p| &p.about.version);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("Version {version}, by PactoTech"))
                                    .color(SOFT)
                                    .small(),
                            );
                            if ui.link(RichText::new("Licences").small()).clicked() {
                                show_licences();
                            }
                        });
                    });
                egui::ScrollArea::vertical().show(ui, |ui| {
                    // A card that is ready needs no form, and its text has the room.
                    if !matches!(self.state, State::Done) {
                        ui.add_enabled_ui(!fixed, |ui| self.form(ui));
                    }
                    self.action(ui);
                    // What just opened goes below the window's edge.
                    if std::mem::take(&mut self.opening) {
                        ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
                    }
                });
            });
    }
}
