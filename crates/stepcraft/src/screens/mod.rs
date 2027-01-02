//! Screens and the transitions between them.
//!
//! ```text
//! (no --profile) Menu --Start--> Wheel --Start--> Gameplay --end--> Results --Start--> Wheel
//!                 ^                |  ^              |  Back / hold Start 2 s   |
//!                 +------Back------+  +--------------+--------------------------+
//! Menu (Down) or Wheel (Start menu) -> Profile -> back there.
//! Wheel (Start menu) -> Online -> Wheel.
//! Wheel (TRAINING on the group list) -> Training -> Wheel.
//! Unlocked: Menu -> Preset (new / edit) -> Menu; Menu -> Settings <-> Offset tester.
//! Back on the menu (or on the wheel without a menu), or Back + Start anywhere: quit.
//!
//! Nobody there for a while on Menu, Style, Wheel or Results -> Attract -> back
//! there (Results: the Wheel) on any press.
//!
//! Kiosk (`--kiosk`): the menu is only the play mode, everyone is a Guest, and
//! whatever would quit goes back to the menu ([`crate::kiosk`]).
//!
//! The menu itself has two steps: the play mode, then who plays (menu.rs).
//!
//! Traditional menu (settings.launcher.menu_style = "traditional"): "Menu" is
//! the play-style screen instead of the pickers:
//! Style --Start--> Wheel --Start--> Gameplay ...
//!                  Wheel --Start, Start--> Modifiers --Start--> Gameplay
//!                                          Modifiers --Back--> Wheel
//! Unlocked: Style -> Settings.
//! ```

pub mod attract;
pub mod folders;
pub mod gameplay;
pub mod leaderboards;
pub mod menu;
pub mod modifiers;
pub mod offset;
pub mod online;
pub mod preset;
pub mod profile;
pub mod question;
pub mod results;
pub mod settings;
pub mod style;
pub mod training;
mod uncounted;
pub mod upnext;
pub mod wheel;

use stepcraft_config::bindings::{BindingLayer, PlayMode};
use stepcraft_config::PlayStyle;
use stepcraft_render::{Frame, Renderer};

use crate::app::{Ctx, Input};

pub use attract::AttractScreen;
pub use gameplay::{GameplayScreen, PlayRequest, PracticeRequest};
pub use leaderboards::LeaderboardsScreen;
pub use menu::MenuScreen;
pub use modifiers::ModifiersScreen;
pub use offset::OffsetScreen;
pub use online::OnlineScreen;
pub use preset::PresetScreen;
pub use profile::ProfileScreen;
pub use results::{ResultsData, ResultsScreen};
pub use settings::{SettingsScreen, Tab};
pub use style::StyleScreen;
pub use training::{GuestTraining, TrainingScreen};
pub use wheel::WheelScreen;

/// What a screen wants after an update.
#[derive(Debug)]
pub enum Next {
    Stay,
    Menu,
    /// Preset editor: None = new preset, Some(name) = edit.
    EditPreset(Option<String>),
    /// A profile in detail, and where it was opened from.
    Profile(String, profile::From),
    Settings,
    /// Settings, opened on a tab.
    SettingsTab(Tab),
    Offset,
    Wheel,
    Play(PlayRequest),
    /// A section of a song on a loop.
    Practice(PracticeRequest),
    /// Modifiers (Start twice on the wheel or on a song on results), then this song.
    PlayerOptions(PlayRequest),
    Results(Box<ResultsData>),
    Training,
    /// The online leaderboards, on a song of the wheel if there is one.
    Leaderboards(Option<Box<online::Target>>),
    /// The online account, opened from the leaderboards of that song.
    Online(Option<Box<online::Target>>),
    /// A profile's online account, from the launcher; `true` starts signing in.
    OnlineAccount(String, bool),
    /// Signing in to get a profile, which plays with this at first.
    SignIn(PlayStyle),
    /// Somebody woke attract mode.
    Wake,
    Quit,
}

/// The current screen.
pub enum Screen {
    Menu(Box<MenuScreen>),
    Wheel(Box<WheelScreen>),
    Gameplay(Box<GameplayScreen>),
    Results(Box<ResultsScreen>),
    Preset(Box<PresetScreen>),
    Profile(Box<ProfileScreen>),
    Settings(Box<SettingsScreen>),
    Offset(Box<OffsetScreen>),
    Training(Box<TrainingScreen>),
    Leaderboards(Box<LeaderboardsScreen>),
    Online(Box<OnlineScreen>),
    /// Traditional menu: play style.
    Style(Box<StyleScreen>),
    /// Modifiers, opened from the wheel or results.
    Options(Box<ModifiersScreen>),
    /// Nobody there: the game plays itself.
    Attract(Box<AttractScreen>),
}

impl Screen {
    /// The main menu: the preset launcher, or the play-style screen in the
    /// traditional menu style. A one-pad kiosk starts on the song wheel.
    pub fn menu(ctx: &mut Ctx) -> Self {
        ctx.new_players();
        if ctx.kiosk_wheel_start() {
            crate::kiosk::start_over(ctx);
            crate::kiosk::seat(ctx, PlayMode::Solo);
            return Self::wheel(ctx);
        }
        if ctx.traditional_menu() {
            Screen::Style(Box::new(StyleScreen::new(ctx)))
        } else {
            Screen::Menu(Box::new(MenuScreen::new(ctx)))
        }
    }

    pub fn wheel(ctx: &mut Ctx) -> Self {
        Screen::Wheel(Box::new(WheelScreen::new(ctx)))
    }

    /// The song, or the wheel saying why it can't start.
    fn song(ctx: &mut Ctx, song: anyhow::Result<GameplayScreen>) -> Self {
        match song {
            Ok(g) => Screen::Gameplay(Box::new(g)),
            Err(e) => {
                log::error!("cannot start song: {e:#}");
                if !ctx.notice.as_ref().is_some_and(|n| n.until > ctx.now) {
                    ctx.notice = Some(crate::app::Notice {
                        title: "Couldn't start this song".into(),
                        detail: format!("{e:#}"),
                        until: ctx.now + crate::app::Notice::SECONDS,
                    });
                }
                Self::wheel(ctx)
            }
        }
    }

    /// Builds the screen a transition asks for.
    pub fn enter(next: Next, ctx: &mut Ctx, renderer: &mut Renderer) -> Self {
        match next {
            Next::Menu => Self::menu(ctx),
            Next::EditPreset(name) => Screen::Preset(Box::new(PresetScreen::new(ctx, name))),
            Next::Profile(name, from) => {
                Screen::Profile(Box::new(ProfileScreen::new(ctx, &name, from)))
            }
            Next::Settings => Screen::Settings(Box::new(SettingsScreen::new(ctx, None))),
            Next::SettingsTab(t) => Screen::Settings(Box::new(SettingsScreen::new(ctx, Some(t)))),
            Next::Training => Screen::Training(Box::new(TrainingScreen::new(ctx))),
            Next::Leaderboards(t) => {
                Screen::Leaderboards(Box::new(LeaderboardsScreen::new(ctx, t.map(|t| *t))))
            }
            Next::Online(t) => Screen::Online(Box::new(OnlineScreen::new(ctx, t.map(|t| *t)))),
            Next::OnlineAccount(name, sign_in) => {
                Screen::Online(Box::new(OnlineScreen::account_of(ctx, &name, sign_in)))
            }
            Next::SignIn(side) => Screen::Online(Box::new(OnlineScreen::sign_in(ctx, side))),
            Next::Offset => Screen::Offset(Box::new(OffsetScreen::new(ctx))),
            Next::Wheel | Next::Stay | Next::Wake | Next::Quit => Self::wheel(ctx),
            Next::Play(req) => {
                let g = GameplayScreen::new(ctx, renderer, req);
                Self::song(ctx, g)
            }
            Next::Practice(req) => {
                let g = GameplayScreen::practice(ctx, renderer, req);
                Self::song(ctx, g)
            }
            Next::PlayerOptions(req) => {
                Screen::Options(Box::new(ModifiersScreen::new(ctx, renderer, req)))
            }
            Next::Results(data) => {
                let before = std::time::Instant::now();
                let results = ResultsScreen::new(ctx, renderer, *data);
                log::debug!(
                    "results opened, ms: {:.1}",
                    before.elapsed().as_secs_f64() * 1000.0
                );
                Screen::Results(Box::new(results))
            }
        }
    }

    /// How inputs are routed to players: the menu decides (players pick
    /// their profiles at the same time), any device drives the play-style screen; everything else
    /// uses the session's mode.
    pub fn input_mode(&self, ctx: &Ctx) -> PlayMode {
        match self {
            Screen::Menu(m) => m.input_mode(),
            Screen::Style(_) => PlayMode::Solo,
            _ => ctx.mode(),
        }
    }

    /// Menu click sounds play here: every menu, but never in a song (or its
    /// pause screen) or the offset tester (its metronome must stay clean).
    pub fn menu_sounds(&self) -> bool {
        match self {
            Screen::Gameplay(_) | Screen::Offset(_) | Screen::Attract(_) => false,
            Screen::Training(t) => !t.playing(),
            _ => true,
        }
    }

    /// A song (or training) is running, not paused.
    pub fn playing(&self) -> bool {
        match self {
            Screen::Gameplay(g) => !g.paused(),
            Screen::Training(t) => t.stepping(),
            _ => false,
        }
    }

    /// True on screens that can take a new song list from the background
    /// scan (they hold no song index, or rebuild from
    /// [`crate::app::Ctx::library_gen`]). Gameplay, results and player
    /// options keep the list they started with until the player is back.
    pub fn takes_library(&self) -> bool {
        !matches!(
            self,
            Screen::Gameplay(_) | Screen::Results(_) | Screen::Options(_) | Screen::Attract(_)
        )
    }

    /// An offer may come up here: the menus, but not Settings.
    pub fn takes_offers(&self) -> bool {
        self.takes_library() && !matches!(self, Screen::Settings(_))
    }

    /// Attract mode may start from here: nothing is lost by it.
    pub fn may_attract(&self) -> bool {
        match self {
            Screen::Menu(_) | Screen::Style(_) | Screen::Wheel(_) => true,
            // Not over a question that is still open.
            Screen::Results(r) => !r.card_open(),
            _ => false,
        }
    }

    /// Attract mode is over; any other screen stays.
    pub fn wake(self, ctx: &mut Ctx, renderer: &mut Renderer) -> Self {
        match self {
            Screen::Attract(s) => s.wake(ctx, renderer),
            s => s,
        }
    }

    /// The song on screen, whoever plays it.
    pub fn song_shown(&self) -> Option<&GameplayScreen> {
        match self {
            Screen::Gameplay(g) => Some(g),
            Screen::Attract(s) => s.game(),
            _ => None,
        }
    }

    /// Menu bindings on menus, game bindings while playing.
    pub fn layer(&self) -> BindingLayer {
        match self {
            Screen::Gameplay(_) => BindingLayer::Game,
            Screen::Training(t) if t.playing() => BindingLayer::Game,
            _ => BindingLayer::Menu,
        }
    }

    pub fn update(&mut self, ctx: &mut Ctx, inputs: &[Input], renderer: &mut Renderer) -> Next {
        match self {
            Screen::Menu(s) => s.update(ctx, inputs, renderer),
            Screen::Wheel(s) => s.update(ctx, inputs, renderer),
            Screen::Gameplay(s) => s.update(ctx, inputs, renderer),
            Screen::Results(s) => s.update(ctx, inputs, renderer),
            Screen::Preset(s) => s.update(ctx, inputs),
            Screen::Profile(s) => s.update(ctx, inputs, renderer),
            Screen::Settings(s) => s.update(ctx, inputs),
            Screen::Offset(s) => s.update(ctx, inputs),
            Screen::Training(s) => {
                let next = s.update(ctx, inputs);
                s.show_visualizer(ctx, renderer);
                next
            }
            Screen::Leaderboards(s) => s.update(ctx, inputs, renderer),
            Screen::Online(s) => s.update(ctx, inputs, renderer),
            Screen::Style(s) => s.update(ctx, inputs),
            Screen::Options(s) => s.update(ctx, inputs),
            Screen::Attract(s) => s.update(ctx, inputs, renderer),
        }
    }

    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        match self {
            Screen::Menu(s) => s.draw(ctx, frame),
            Screen::Wheel(s) => s.draw(ctx, frame),
            Screen::Gameplay(s) => s.draw(ctx, frame),
            Screen::Results(s) => s.draw(ctx, frame),
            Screen::Preset(s) => s.draw(ctx, frame),
            Screen::Profile(s) => s.draw(ctx, frame),
            Screen::Settings(s) => s.draw(ctx, frame),
            Screen::Offset(s) => s.draw(ctx, frame),
            Screen::Training(s) => s.draw(ctx, frame),
            Screen::Leaderboards(s) => s.draw(ctx, frame),
            Screen::Online(s) => s.draw(ctx, frame),
            Screen::Style(s) => s.draw(ctx, frame),
            Screen::Options(s) => s.draw(ctx, frame),
            Screen::Attract(s) => s.draw(ctx, frame),
        }
    }

    /// The lights this screen drives itself (gameplay); `None` = the menu
    /// chase.
    pub fn lights(&self, ctx: &Ctx) -> Option<stepcraft_lights::LightState> {
        match self {
            Screen::Gameplay(s) => Some(s.lights(ctx)),
            Screen::Attract(s) => s.game().map(|g| g.lights(ctx)),
            Screen::Training(s) => s.lights(ctx),
            _ => None,
        }
    }

    /// The screen, as Pacto Game Signals names it.
    pub fn signal_screen(&self) -> stepcraft_lights::pgs::GameScreen {
        use stepcraft_lights::pgs::GameScreen;
        match self {
            Screen::Menu(_) | Screen::Style(_) | Screen::Preset(_) | Screen::Profile(_) => {
                GameScreen::Menu
            }
            Screen::Wheel(_) | Screen::Options(_) | Screen::Leaderboards(_) | Screen::Online(_) => {
                GameScreen::Select
            }
            Screen::Gameplay(_) => GameScreen::Gameplay,
            Screen::Training(t) if t.playing() => GameScreen::Gameplay,
            Screen::Training(_) => GameScreen::Select,
            Screen::Results(_) => GameScreen::Results,
            Screen::Attract(_) => GameScreen::Attract,
            Screen::Settings(_) | Screen::Offset(_) => GameScreen::Settings,
        }
    }

    /// Add this screen's own Pacto Game Signals (gameplay: beat, song and
    /// players).
    pub fn signals(&self, s: &mut stepcraft_lights::GameSignals) {
        if let Some(g) = self.song_shown() {
            g.signals(s);
        }
    }

    /// Called before switching away: stop sounds, free textures.
    pub fn leave(&mut self, ctx: &mut Ctx, renderer: &mut Renderer) {
        match self {
            Screen::Wheel(s) => s.leave(ctx, renderer),
            Screen::Gameplay(s) => s.leave(ctx, renderer),
            Screen::Offset(s) => s.leave(ctx),
            Screen::Training(s) => s.leave(ctx),
            Screen::Results(s) => s.leave(ctx, renderer),
            Screen::Options(s) => s.leave(renderer),
            Screen::Attract(s) => s.leave(ctx, renderer),
            Screen::Menu(s) => s.leave(ctx),
            Screen::Leaderboards(s) => s.leave(ctx, renderer),
            Screen::Preset(_)
            | Screen::Profile(_)
            | Screen::Settings(_)
            | Screen::Style(_)
            | Screen::Online(_) => {}
        }
    }
}
