use crate::audio::Output;
use crate::instance::Message;
use crate::library::{self, Library, Loaded, News};
use crate::plays;
use crate::settings::{Reaction, Settings};
use crate::tray;
use crate::ui::corner::{self, Panel};
use crate::ui::dialogs::{self, Choose};
use crate::ui::home::{self, Cover, Home};
use crate::ui::theme::*;
use crate::ui::{analyzer, playbar};
use crate::viewer::Viewer;
use egui::{Align2, Color32, Key, Rect, Sense, Ui, pos2, vec2};
use egui_wgpu::wgpu::TextureFormat;
use rewind_core::sim::Ruleset;
use rewind_library::{ClientKind, Folder, Score};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// Desktops use it to recognise the window.
pub const APP_ID: &str = "rewind-rs";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Home,
    Analyzer,
}

enum Picked {
    Replay(PathBuf),
    Folder(Choose, PathBuf),
}

/// How to start watching a replay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    Playing,
    Paused,
    AtLastMiss,
}

/// A play that appeared while the user was watching another one.
struct Arrival {
    replay: PathBuf,
    name: String,
    start: Start,
}

struct Toast {
    text: String,
    since: Instant,
    is_error: bool,
}

pub struct App {
    page: Page,
    /// Requests from other copies of the program.
    messages: Receiver<Message>,
    settings: Settings,
    saved: Settings,
    library: Library,
    /// What went wrong with each folder of the settings.
    problems: HashMap<usize, String>,
    home: Home,
    viewer: Option<Viewer>,
    /// The replay in the viewer, or the one that is loading.
    current: Option<PathBuf>,
    start: Start,
    /// Show the most recent play as soon as the list is known.
    wants_latest: bool,
    arrival: Option<Arrival>,
    was_focused: bool,
    /// The panel that is open on the left.
    panel: Option<Panel>,
    loading: Option<Receiver<Loaded>>,
    /// The replay itself is not ready yet; its song or background may come later.
    waiting: bool,
    /// The list of shortcuts is open.
    shows_help: bool,
    picked: Option<Receiver<Picked>>,
    toast: Option<Toast>,
    screenshot: Option<Receiver<Result<PathBuf, String>>>,
    target: TextureFormat,
}

impl App {
    pub fn new(cc: &eframe::CreationContext, first: Message, messages: Receiver<Message>) -> App {
        install(&cc.egui_ctx);
        let mut settings = Settings::load();
        settings.add_found_folders(rewind_library::find_folders());
        let library = Library::open(&settings.folders, cc.egui_ctx.clone());
        let target = cc.wgpu_render_state.as_ref().expect("the app always uses wgpu").target_format;
        let mut app = App {
            page: Page::Home,
            messages,
            saved: settings.clone(),
            settings,
            library,
            problems: HashMap::new(),
            home: Home::new(cc.egui_ctx.clone()),
            viewer: None,
            current: None,
            start: Start::Paused,
            wants_latest: false,
            arrival: None,
            was_focused: true,
            panel: None,
            loading: None,
            waiting: false,
            shows_help: false,
            picked: None,
            toast: None,
            screenshot: None,
            target,
        };
        match first {
            Message::Open(path) => app.open(path, Start::Playing, &cc.egui_ctx),
            Message::Latest => {
                app.open_latest(&cc.egui_ctx);
                raise(&cc.egui_ctx);
            }
            _ => app.open_latest(&cc.egui_ctx),
        }
        app
    }

    /// Starts or closes the tray icon to match the settings.
    pub fn follow_tray(&self) {
        // In the tests the program is not this one.
        if !cfg!(test) {
            tray::follow_settings(&self.settings);
        }
    }

    fn obey(&mut self, message: Message, ctx: &egui::Context) {
        match message {
            Message::Front => raise(ctx),
            Message::Latest => {
                self.open_latest(ctx);
                raise(ctx);
            }
            Message::Open(path) => {
                self.open(path, Start::Playing, ctx);
                raise(ctx);
            }
            Message::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Message::Ping | Message::Reload => {}
        }
    }

    /// Opens the most recent play, now or when the plays have been read.
    fn open_latest(&mut self, ctx: &egui::Context) {
        if !self.home.has_scores() {
            self.wants_latest = true;
            self.waiting = true;
            self.page = Page::Analyzer;
            return;
        }
        self.wants_latest = false;
        // It ended there, so that is what there is to look at.
        let start = |s: &Score| if s.failed { Start::AtLastMiss } else { Start::Paused };
        match self.home.scores().first().map(|s| (s.replay.clone(), start(s))) {
            Some((path, start)) if self.current.as_ref() != Some(&path) => self.open(path, start, ctx),
            Some(_) => self.page = Page::Analyzer,
            None => {
                self.waiting = false;
                self.page = Page::Home;
            }
        }
    }

    pub fn open(&mut self, path: PathBuf, start: Start, ctx: &egui::Context) {
        self.current = Some(path.clone());
        self.start = start;
        self.panel = self.panel.filter(|&p| p != Panel::Recent);
        self.wants_latest = false;
        self.arrival = None;
        if let Some(viewer) = &self.viewer {
            viewer.clock.pause();
        }
        self.loading = Some(library::load(path, self.library.clients.clone(), ctx.clone()));
        self.waiting = true;
        self.page = Page::Analyzer;
    }

    fn notify(&mut self, text: impl Into<String>, is_error: bool) {
        self.toast = Some(Toast { text: text.into(), since: Instant::now(), is_error });
    }

    /// Reacts to a play that was just made. It never replaces the one that is being watched.
    fn arrive(&mut self, replay: PathBuf, name: String, reaction: Reaction, ctx: &egui::Context) {
        if reaction == Reaction::Nothing || self.current.as_ref() == Some(&replay) {
            return;
        }
        let start = if reaction == Reaction::Show { Start::AtLastMiss } else { Start::Paused };
        let is_watching = self.viewer.as_ref().is_some_and(|v| v.clock.is_playing());
        if ctx.input(|i| i.focused) || is_watching {
            self.arrival = Some(Arrival { replay, name, start });
            return;
        }
        self.open(replay, start, ctx);
        if reaction == Reaction::Show {
            raise(ctx);
        }
    }

    fn set_scores(&mut self, scores: Vec<Score>, ctx: &egui::Context) {
        let new = plays::added(self.home.scores(), &scores).first().map(|&s| s.clone());
        let is_first_time = !self.home.has_scores();
        self.home.set_scores(scores);
        if is_first_time && self.page == Page::Home {
            self.choose_current();
        }
        if self.wants_latest {
            self.open_latest(ctx);
        } else if let Some(score) = new {
            let reaction = if score.failed { self.settings.after_failing } else { self.settings.after_finishing };
            self.arrive(score.replay, format!("{} [{}]", score.title, score.difficulty), reaction, ctx);
        }
    }

    /// Returning to the window is a good moment to change to the play that was waiting.
    fn follow_focus(&mut self, ctx: &egui::Context) {
        let focused = ctx.input(|i| i.focused);
        if focused
            && !self.was_focused
            && let Some(arrival) = self.arrival.take()
        {
            self.open(arrival.replay, arrival.start, ctx);
        }
        self.was_focused = focused;
    }

    fn receive(&mut self, ctx: &egui::Context) {
        let messages: Vec<Message> = self.messages.try_iter().collect();
        for message in messages {
            self.obey(message, ctx);
        }
        let news: Vec<News> = self.library.news.try_iter().collect();
        for news in news {
            match news {
                News::Scores(scores) => self.set_scores(scores, ctx),
                News::Problem(folder, text) => {
                    self.problems.insert(folder, text.clone());
                    self.notify(text, true);
                }
                News::Exported(path) if self.settings.open_exports => {
                    let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                    self.arrive(path, name, Reaction::Load, ctx);
                }
                News::Exported(_) => {}
            }
        }
        let loaded: Vec<Loaded> = self.loading.iter().flat_map(|l| l.try_iter()).collect();
        for loaded in loaded {
            match loaded {
                Loaded::Session(session) => {
                    let viewer = Viewer::new(*session, self.settings.effective_volume());
                    ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!("{} – rewind", viewer.session.title)));
                    match self.start {
                        Start::Playing => viewer.toggle(),
                        Start::Paused => {}
                        Start::AtLastMiss => viewer.jump_to_last_miss(),
                    }
                    self.viewer = Some(viewer);
                    self.waiting = false;
                }
                Loaded::Picture(picture) => {
                    if let Some(viewer) = &mut self.viewer {
                        viewer.picture = Some(picture);
                    }
                }
                Loaded::Song(song) => {
                    if let Some(viewer) = &mut self.viewer {
                        match Output::start(song, viewer.clock.clone(), self.settings.audio_offset) {
                            Ok(output) => viewer.audio = Some(output),
                            Err(e) => self.notify(format!("There is no sound: {e}"), true),
                        }
                    }
                }
                Loaded::Failed(text) => {
                    self.waiting = false;
                    if self.viewer.is_none() {
                        self.current = None;
                        self.page = Page::Home;
                    }
                    self.notify(text, true);
                }
                Loaded::Warning(text) => self.notify(text, false),
            }
        }
        if let Some(picked) = self.picked.as_ref().and_then(|p| p.try_recv().ok()) {
            self.picked = None;
            match picked {
                Picked::Replay(path) => self.open(path, Start::Playing, ctx),
                Picked::Folder(choose, path) => self.use_folder(choose, path),
            }
        }
        if let Some(saved) = self.screenshot.as_ref().and_then(|s| s.try_recv().ok()) {
            self.screenshot = None;
            match saved {
                Ok(path) => self.notify(format!("Saved to {}", path.display()), false),
                Err(e) => self.notify(format!("Could not save the screenshot: {e}"), true),
            }
        }
    }

    fn use_folder(&mut self, choose: Choose, path: PathBuf) {
        let is_new = match choose {
            Choose::Change(n) => self.settings.move_folder(n, &path),
            Choose::Add => {
                let kind = rewind_library::detect(&path);
                if kind.is_none() {
                    self.notify("There are no osu! databases here. Choose which client it works like", true);
                }
                let mut folder = Folder::new(kind.unwrap_or(ClientKind::Lazer), path);
                if let Some(name) = folder.path.file_name() {
                    folder.name = name.to_string_lossy().into_owned();
                }
                self.settings.add_folder(folder)
            }
        };
        if !is_new {
            self.notify("That folder is already in the list", false);
        }
    }

    fn take_screenshot(&mut self, ctx: &egui::Context) {
        let (sender, receiver) = channel();
        self.screenshot = Some(receiver);
        let repaint = ctx.clone();
        let callback = egui::ScreenshotCallback::new(move |image| {
            // Encoding takes a while and this runs in the interface thread.
            std::thread::spawn(move || {
                let _ = sender.send(save_screenshot(&image));
                repaint.request_repaint();
            });
        });
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(callback));
    }

    /// Asks for a file in another thread, because the dialog blocks until it is closed.
    fn pick(&mut self, ctx: &egui::Context, folder: Option<Choose>) {
        let (sender, receiver) = channel();
        self.picked = Some(receiver);
        let ctx = ctx.clone();
        let start = self.library.clients.iter().map(|c| c.exports()).find(|p| p.is_dir());
        std::thread::spawn(move || {
            let picked = match folder {
                Some(folder) => rfd::FileDialog::new().pick_folder().map(|p| Picked::Folder(folder, p)),
                None => {
                    let mut dialog = rfd::FileDialog::new().add_filter("osu! replay", &["osr"]);
                    if let Some(start) = start {
                        dialog = dialog.set_directory(start);
                    }
                    dialog.pick_file().map(Picked::Replay)
                }
            };
            if let Some(picked) = picked {
                let _ = sender.send(picked);
                ctx.request_repaint();
            }
        });
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::O)) {
            self.pick(ctx, None);
        }
        let dropped = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned()));
        if let Some(path) = dropped {
            self.open(path, Start::Playing, ctx);
        }
        if !self.shows_help && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::F)) {
            if self.page == Page::Analyzer {
                self.go_home();
            }
            self.panel = None;
            self.home.search();
        }
        // Whatever is open takes the key for itself.
        let is_free = !self.shows_help && self.panel != Some(Panel::Settings) && !egui::Popup::is_any_open(ctx);
        if is_free && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            match self.page {
                Page::Analyzer => self.go_home(),
                Page::Home => {
                    if self.home.clear_search() {
                        self.choose_current();
                    }
                }
            }
        }
        // The settings leave the play in sight, and it can still be controlled.
        if self.page == Page::Analyzer && !self.shows_help {
            for (key, older) in [(Key::PageUp, false), (Key::PageDown, true)] {
                if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key))
                    && let Some(current) = &self.current
                    && let Some(next) = plays::neighbour(self.home.scores(), current, older)
                {
                    let path = next.replay.clone();
                    self.open(path, Start::Playing, ctx);
                }
            }
        }
        let Some(viewer) = &mut self.viewer else { return };
        if self.page != Page::Analyzer || self.shows_help || ctx.egui_wants_keyboard_input() {
            return;
        }
        ctx.input(|i| {
            let step = match i.modifiers {
                m if m.command => 1.0,
                m if m.shift => 1000.0,
                _ => 1000.0 / 60.0 * viewer.session.rules.rate,
            };
            for event in &i.events {
                let egui::Event::Key { key, pressed: true, repeat, .. } = event else { continue };
                match key {
                    Key::ArrowLeft | Key::A => {
                        viewer.clock.pause();
                        viewer.nudge(-step);
                    }
                    Key::ArrowRight | Key::D => {
                        viewer.clock.pause();
                        viewer.nudge(step);
                    }
                    Key::ArrowUp | Key::W => viewer.step_speed(1),
                    Key::ArrowDown | Key::S => viewer.step_speed(-1),
                    Key::Q => viewer.jump(-1),
                    Key::E => viewer.jump(1),
                    _ if *repeat => {}
                    Key::Space => viewer.toggle(),
                    Key::F => viewer.hidden = !viewer.hidden,
                    Key::L => self.panel = toggled(self.panel, Panel::Recent),
                    Key::H => self.settings.show_panels = !self.settings.show_panels,
                    Key::R => viewer.set_ruleset(match viewer.session.ruleset {
                        Ruleset::Lazer => Ruleset::Stable,
                        Ruleset::Stable => Ruleset::Lazer,
                    }),
                    Key::M => self.settings.muted = !self.settings.muted,
                    _ => {}
                }
            }
        });
    }

    fn content(&mut self, ui: &mut Ui, rect: Rect) {
        let ctx = ui.ctx().clone();
        if self.page == Page::Home {
            let cover = match (self.shows_help, self.panel) {
                (true, _) => Cover::Everything,
                (_, Some(_)) => Cover::Panel,
                _ => Cover::Nothing,
            };
            match self.home.show(ui, rect, &self.settings, &self.library.clients, cover, self.target) {
                Some(home::Action::Open(path)) => self.open(path, Start::Playing, &ctx),
                Some(home::Action::Browse) => self.pick(&ctx, None),
                Some(home::Action::Help) => self.shows_help = true,
                None => {}
            }
        } else {
            self.watch(ui, rect);
        }
    }

    /// The buttons at the top left and their panels.
    fn corner(&mut self, ctx: &egui::Context, rect: Rect) {
        let in_library = self.page == Page::Home;
        // The bar at the bottom can still be used.
        let area = if in_library { rect } else { rect.with_max_y(rect.bottom() - playbar::HEIGHT) };
        let contents = corner::Contents {
            scores: self.home.scores(),
            active: self.current.as_deref(),
            settings: &mut self.settings,
            problems: &self.problems,
        };
        match corner::show(ctx, area, in_library, self.panel, contents) {
            Some(corner::Action::Library) if in_library => {
                self.panel = None;
                self.home.go_to_top();
            }
            Some(corner::Action::Library) => self.go_home(),
            Some(corner::Action::Toggle(panel)) => self.panel = toggled(self.panel, panel),
            Some(corner::Action::Open(path)) if self.current.as_ref() == Some(&path) => self.panel = None,
            Some(corner::Action::Open(path)) => self.open(path, Start::Playing, ctx),
            Some(corner::Action::Choose(folder)) => self.pick(ctx, Some(folder)),
            None => {}
        }
        // After the settings, whose fields use the key to leave them.
        if self.panel == Some(Panel::Settings)
            && !self.shows_help
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
        {
            self.panel = None;
        }
    }

    fn go_home(&mut self) {
        if let Some(viewer) = &self.viewer {
            viewer.clock.pause();
        }
        self.page = Page::Home;
        self.panel = None;
        self.choose_current();
    }

    /// Selects the play of the analyzer in the library, if it is there.
    fn choose_current(&mut self) {
        let Some(path) = &self.current else { return };
        // While another one is being read, the viewer still has the last one.
        let replay = self.viewer.as_ref().filter(|_| !self.waiting).map(|v| &v.session.replay);
        if let Some(play) = plays::find(self.home.scores(), path, replay).map(|s| s.replay.clone()) {
            self.home.choose(&play);
        }
    }

    /// The analyzer, or a sign that its replay is being read.
    fn watch(&mut self, ui: &mut Ui, rect: Rect) {
        let ctx = ui.ctx().clone();
        if self.waiting {
            let spinner = Rect::from_center_size(rect.center(), vec2(48.0, 48.0));
            ui.put(spinner, egui::Spinner::new().size(40.0).color(ACCENT));
            return;
        }
        let Some(viewer) = &mut self.viewer else { return };
        let action = analyzer::show(ui, rect, viewer, &mut self.settings, self.target);
        if viewer.clock.is_playing() {
            if viewer.clock.has_ended() {
                viewer.clock.pause();
            }
            ctx.request_repaint();
        }
        match action {
            Some(playbar::Action::Help) => self.shows_help = true,
            Some(playbar::Action::Open) => self.pick(&ctx, None),
            Some(playbar::Action::Screenshot) => self.take_screenshot(&ctx),
            None => {}
        }
    }

    /// Offers a new play without interrupting the one being watched.
    fn show_arrival(&mut self, ctx: &egui::Context) {
        let Some(arrival) = &self.arrival else { return };
        let mut answer = None;
        let place = egui::Area::new(egui::Id::unique("arrival"))
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_TOP, vec2(0.0, 76.0));
        place.show(ctx, |ui| {
            let margin = egui::Margin { left: 16, right: 6, top: 6, bottom: 6 };
            egui::Frame::new().fill(SELECTED).inner_margin(margin).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("New play").font(bold(14.0)));
                    ui.label(&arrival.name);
                    let (open, _) = ui.allocate_exact_size(vec2(72.0, 32.0), Sense::hover());
                    if main_button(ui, open, "Open", 14.0).clicked() {
                        answer = Some(true);
                    }
                    if close_button(ui, 14.0, "Keep watching this one").clicked() {
                        answer = Some(false);
                    }
                });
            });
        });
        if let Some(open) = answer
            && let Some(arrival) = self.arrival.take()
            && open
        {
            self.open(arrival.replay, arrival.start, ctx);
        }
    }

    fn show_toast(&mut self, ctx: &egui::Context) {
        const LIFE: f32 = 5.0;
        let Some(toast) = &self.toast else { return };
        let age = toast.since.elapsed().as_secs_f32();
        if age > LIFE {
            self.toast = None;
            return;
        }
        let shown = (age / 0.2).min((LIFE - age) / 0.4).clamp(0.0, 1.0);
        let screen = ctx.content_rect();
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("toast")));
        let width = (screen.width() - 200.0).max(200.0);
        let text = elided(&painter, &toast.text, regular(14.0), faded(TEXT, shown), width);
        let size = text.size() + vec2(56.0, 24.0);
        let center = pos2(screen.center().x, screen.bottom() - 150.0 + (1.0 - shown) * 12.0);
        let rect = Rect::from_center_size(center, size);
        let (fill, glyph) = if toast.is_error {
            (Color32::from_rgb(120, 30, 46), icon::WARNING_CIRCLE)
        } else {
            (SELECTED, icon::INFO)
        };
        painter.rect_filled(rect, 0, faded(fill, shown));
        painter.text(pos2(rect.left() + 24.0, center.y), Align2::CENTER_CENTER, glyph, icons(18.0), faded(TEXT, shown));
        painter.galley(pos2(rect.left() + 42.0, center.y - text.size().y * 0.5), text, TEXT);
        ctx.request_repaint_after(Duration::from_millis(if shown < 1.0 { 16 } else { 200 }));
    }

    fn apply_settings(&mut self, ctx: &egui::Context) {
        if self.settings == self.saved || ctx.input(|i| i.pointer.any_down()) || ctx.egui_wants_keyboard_input() {
            // Sound changes should be heard while the slider is still being dragged. The rest waits
            // until the user has finished.
            self.apply_sound();
            return;
        }
        self.apply_sound();
        if self.settings.folders != self.saved.folders {
            self.problems.clear();
            self.library = Library::open(&self.settings.folders, ctx.clone());
        }
        self.settings.save();
        self.follow_tray();
        self.saved = self.settings.clone();
    }

    fn apply_sound(&self) {
        if let Some(viewer) = &self.viewer {
            viewer.clock.set_volume(self.settings.effective_volume());
            if let Some(audio) = &viewer.audio {
                audio.set_offset(self.settings.audio_offset);
            }
        }
    }
}

impl eframe::App for App {
    /// Also runs while the window is hidden.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.receive(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.follow_focus(&ctx);
        self.shortcuts(&ctx);
        let screen = ctx.content_rect();
        ui.painter().rect_filled(screen, 0, BACKGROUND);
        self.content(ui, screen);
        self.corner(&ctx, screen);
        if self.shows_help && dialogs::help(&ctx) {
            self.shows_help = false;
        }
        self.show_arrival(&ctx);
        self.show_toast(&ctx);
        self.apply_settings(&ctx);
    }
}

/// Only one panel is open at once.
fn toggled(open: Option<Panel>, panel: Panel) -> Option<Panel> {
    if open == Some(panel) { None } else { Some(panel) }
}

/// Brings the window to the front, as far as the system allows it.
fn raise(ctx: &egui::Context) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        std::thread::spawn(focus_in_hyprland);
    }
}

/// Hyprland ignores windows that ask for the focus, unless it is told to give it.
fn focus_in_hyprland() {
    let dispatch = |arguments: &[&str]| {
        let output = std::process::Command::new("hyprctl").arg("dispatch").args(arguments).output();
        output.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned()).unwrap_or_default()
    };
    let window = format!("class:^({APP_ID})$");
    // A new window needs a moment to appear.
    for _ in 0..20 {
        let mut answer = dispatch(&[&format!("hl.dsp.focus({{ window = \"{window}\" }})")]);
        if answer != "ok" && !answer.contains("not found") {
            // Versions before the Lua configuration.
            answer = dispatch(&["focuswindow", &window]);
        }
        if answer == "ok" {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn save_screenshot(image: &egui::ColorImage) -> Result<PathBuf, String> {
    let folder = dirs::picture_dir().or_else(dirs::home_dir).ok_or("there is no pictures folder")?.join("rewind");
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let seconds = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let path = folder.join(format!("rewind-{seconds}.png"));
    write_png(image, &path)?;
    Ok(path)
}

fn write_png(image: &egui::ColorImage, path: &Path) -> Result<(), String> {
    let [width, height] = image.resolution().map(|v| v as u32);
    let bytes: Vec<u8> = image.pixels().iter().flat_map(|p| [p.r(), p.g(), p.b()]).collect();
    image::save_buffer(path, &bytes, width, height, image::ExtendedColorType::Rgb8).map_err(|e| e.to_string())
}

/// Renders pages without a window. Run it with `REWIND_REPLAY=… REWIND_SHOTS=folder
/// cargo test -p rewind-rs --release -- --ignored shots`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::EventKind;
    use crate::settings::{Notes, PreviewStart};
    use egui_kittest::Harness;

    fn settle(harness: &mut Harness<App>, mut ready: impl FnMut(&App) -> bool) {
        for _ in 0..600 {
            harness.step();
            if ready(harness.state()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        for _ in 0..12 {
            harness.step();
        }
    }

    #[test]
    #[ignore = "needs a GPU, osu! and a replay"]
    fn shots() {
        let folder = PathBuf::from(std::env::var_os("REWIND_SHOTS").expect("where to save the images"));
        let replay = std::env::var_os("REWIND_REPLAY").map(PathBuf::from).expect("which replay to show");
        let size = std::env::var("REWIND_SIZE").ok().and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some(vec2(w.parse().ok()?, h.parse().ok()?))
        });
        let mut harness = Harness::builder()
            .with_size(size.unwrap_or(vec2(1600.0, 900.0)))
            .with_step_dt(1.0 / 60.0)
            .wgpu()
            .build_eframe(|cc| {
                cc.egui_ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
                App::new(cc, Message::Open(replay), channel().1)
            });
        settle(&mut harness, |app| app.viewer.as_ref().is_some_and(|v| v.picture.is_some()));
        let shot = |harness: &mut Harness<App>, name: &str| {
            for _ in 0..24 {
                harness.step();
                std::thread::sleep(Duration::from_millis(8));
            }
            harness.render().expect("it can be drawn").save(folder.join(name)).unwrap();
        };

        let app = harness.state_mut();
        app.toast = None;
        let viewer = app.viewer.as_ref().unwrap();
        viewer.clock.pause();
        let session = viewer.session.clone();
        let causes = |harness: &mut Harness<App>, suffix: &str| {
            let session = harness.state().viewer.as_ref().unwrap().session.clone();
            for cause in rewind_core::analysis::Cause::ALL {
                let same: Vec<_> = session.analysis.misses.iter().filter(|m| m.cause == cause).collect();
                if let Some(miss) = same.get(same.len() / 2) {
                    harness.state().viewer.as_ref().unwrap().clock.seek(session.moment(miss) + 1.0);
                    shot(harness, &format!("{}{suffix}.png", cause.label().replace(' ', "-")));
                }
            }
        };
        causes(&mut harness, "");
        let slider = session.map.objects.iter().skip(40).find(|o| o.slider().is_some_and(|s| s.spans > 1));
        if let Some(slider) = slider.or(session.map.objects.iter().find(|o| o.slider().is_some())) {
            harness.state().viewer.as_ref().unwrap().clock.seek(slider.time + slider.duration() * 0.3);
            shot(&mut harness, "slider.png");
        }
        let is_hit = |i: &usize| session.fates[*i].head.is_some_and(|(_, hit)| hit);
        if let Some(i) = (session.map.objects.len() / 3..session.map.objects.len()).find(is_hit) {
            let map = &session.map;
            let appearing = map.objects[i].time - map.preempt + map.fade_in * 0.4;
            let leaving = session.fates[i].head.unwrap().0 + 70.0 * session.rules.rate;
            for (time, name) in [(appearing, "fade-in.png"), (leaving, "fade-out.png")] {
                harness.state().viewer.as_ref().unwrap().clock.seek(time);
                shot(&mut harness, name);
            }
        }
        // The same moments with everything on and with everything off.
        let hit = |i: &usize| session.fates[*i].head.is_some_and(|(_, hit)| hit);
        for spans in [1, 2, 3] {
            let is_it = |i: &usize| {
                let object = &session.map.objects[*i];
                object.slider().is_some_and(|s| s.spans == spans) && object.duration() > 150.0 * spans as f64
            };
            let Some(i) = (0..session.map.objects.len()).filter(hit).find(is_it) else { continue };
            let object = &session.map.objects[i];
            let span = object.slider().unwrap().span_duration;
            for (time, moment) in [
                (object.time - session.map.preempt * 0.85, "in"),
                (session.fates[i].head.unwrap().0 + 20.0, "hit"),
                (object.end_time - span * 0.4, "out"),
            ] {
                for on in [true, false] {
                    harness.state_mut().settings.notes =
                        Notes { fade_in: on, fade_out: on, snake_in: on, snake_out: on };
                    harness.state().viewer.as_ref().unwrap().clock.seek(time);
                    shot(&mut harness, &format!("notes-{spans}-{moment}-{on}.png"));
                }
            }
        }
        harness.state_mut().settings.notes = Notes::default();
        let other = match session.ruleset {
            Ruleset::Lazer => Ruleset::Stable,
            Ruleset::Stable => Ruleset::Lazer,
        };
        let started = Instant::now();
        harness.state_mut().viewer.as_mut().unwrap().set_ruleset(other);
        println!("judged again in {:?}", started.elapsed());
        let viewer = harness.state().viewer.as_ref().unwrap();
        for session in [&session, &viewer.session] {
            let counts = EventKind::ALL.map(|k| session.events.iter().filter(|e| e.kind == k).count());
            let t = session.timeline.last();
            assert_eq!(counts, [t.miss, t.slider_breaks, t.meh, t.ok].map(|n| n as usize));
        }
        shot(&mut harness, "other-rules.png");
        causes(&mut harness, "-other");
        harness.state_mut().viewer.as_mut().unwrap().set_ruleset(session.ruleset);
        harness.state_mut().panel = Some(Panel::Settings);
        harness.state_mut().problems.insert(1, "Folder not found: /mnt/old/osu!".into());
        shot(&mut harness, "settings.png");
        let press = |harness: &mut Harness<App>, place: egui::Pos2| {
            harness.hover_at(place);
            harness.step();
            harness.drag_at(place);
            harness.step();
            harness.drop_at(place);
            harness.step();
        };
        // Each change is undone, because they are saved.
        let before = harness.state().settings.clone();
        press(&mut harness, pos2(534.0, 208.0));
        assert_ne!(harness.state().settings.show_border, before.show_border);
        press(&mut harness, pos2(534.0, 208.0));
        // Tall enough to see every setting.
        harness.set_size(vec2(1600.0, 1200.0));
        for (n, y) in [288.0, 332.0, 376.0, 420.0].into_iter().enumerate() {
            let notes = |h: &Harness<App>| {
                let n = h.state().settings.notes;
                [n.fade_in, n.fade_out, n.snake_in, n.snake_out]
            };
            let old = notes(&harness);
            press(&mut harness, pos2(534.0, y));
            assert!((0..4).all(|i| (notes(&harness)[i] != old[i]) == (i == n)));
            press(&mut harness, pos2(534.0, y));
        }
        press(&mut harness, pos2(296.0, 629.0));
        assert_eq!(harness.state().settings.volume, 0.0);
        harness.state_mut().settings.volume = before.volume;
        press(&mut harness, pos2(372.0, 799.0));
        assert_eq!(harness.state().settings.after_finishing, Reaction::Nothing);
        harness.state_mut().settings = before.clone();
        harness.step();
        press(&mut harness, pos2(80.0, 979.0));
        harness.key_press(Key::Escape);
        harness.step();
        assert!(harness.state().panel.is_some(), "the first one only leaves the name");
        harness.key_press(Key::Escape);
        harness.step();
        assert!(harness.state().panel.is_none() && harness.state().page == Page::Analyzer);
        assert!(harness.state().settings == before);
        harness.state_mut().panel = Some(Panel::Settings);
        harness.set_size(vec2(780.0, 500.0));
        shot(&mut harness, "settings-tiny.png");
        harness.set_size(vec2(1600.0, 900.0));
        harness.state_mut().problems.clear();
        harness.state_mut().panel = None;
        harness.state_mut().shows_help = true;
        shot(&mut harness, "help.png");
        harness.set_size(vec2(1100.0, 640.0));
        shot(&mut harness, "help-small.png");
        harness.set_size(vec2(1600.0, 900.0));
        harness.state_mut().shows_help = false;
        harness.state_mut().page = Page::Home;
        settle(&mut harness, |app| app.home.has_scores());
        harness.state_mut().settings.preview = PreviewStart::OnClick;
        harness.state_mut().go_home();
        settle(&mut harness, |app| app.home.is_preview_ready());
        shot(&mut harness, "home.png");
        let position = |harness: &Harness<App>| harness.state().home.preview_position();
        assert_eq!(position(&harness), None);
        press(&mut harness, pos2(1300.0, 120.0));
        for name in ["preview-entry.png", "preview.png", "preview-later.png"] {
            shot(&mut harness, name);
        }
        let reached = position(&harness).expect("a click starts it");
        harness.state_mut().shows_help = true;
        harness.step();
        let paused = position(&harness);
        shot(&mut harness, "preview-paused.png");
        assert_eq!(position(&harness), paused, "it waits behind the shortcuts");
        harness.state_mut().shows_help = false;
        shot(&mut harness, "preview-again.png");
        assert!(position(&harness).unwrap() > reached);
        harness.state_mut().settings.preview = PreviewStart::Instantly;
        press(&mut harness, pos2(1300.0, 120.0));
        shot(&mut harness, "preview-exit.png");
        shot(&mut harness, "preview-stopped.png");
        assert_eq!(position(&harness), None, "it stays stopped");
        harness.state_mut().settings.preview = before.preview;
        let opened = harness.state().current.clone().unwrap();
        let app = harness.state_mut();
        let is_stored = app.home.scores().iter().any(|s| s.replay == opened);
        println!("the replay is in the library: {is_stored}");
        // A copy elsewhere is the same play.
        app.current = Some("/nowhere/exported.osr".into());
        app.go_home();
        if is_stored {
            assert_eq!(app.home.chosen(), Some(opened.as_path()));
        }
        if let Some(a_try) = app.home.some_try() {
            app.current = Some(a_try.clone());
            app.go_home();
            assert_eq!(app.home.chosen(), Some(a_try.as_path()));
            shot(&mut harness, "home-back.png");
            assert_eq!(harness.state().home.chosen(), Some(a_try.as_path()));
            // The search hides it, and stays when coming back.
            press(&mut harness, pos2(300.0, 30.0));
            harness.event(egui::Event::Text("nothing is called like this".into()));
            harness.step();
            harness.step();
            harness.state_mut().go_home();
            assert_eq!(harness.state().home.line_count(), 0);
            harness.key_press(Key::Escape);
            harness.step();
            assert_eq!(harness.state().home.chosen(), Some(a_try.as_path()));
        }
        harness.state_mut().current = Some(opened);
        // With the cursor in the search field, and after leaving it.
        let lines = harness.state().home.line_count();
        for leaves in [false, true] {
            press(&mut harness, pos2(300.0, 30.0));
            harness.event(egui::Event::Text("nothing is called like this".into()));
            harness.step();
            harness.step();
            assert_eq!(harness.state().home.line_count(), 0);
            if leaves {
                press(&mut harness, pos2(300.0, 700.0));
                assert!(!harness.ctx.egui_wants_keyboard_input());
            }
            for _ in 0..2 {
                harness.key_press(Key::Escape);
                harness.step();
                assert_eq!(harness.state().home.line_count(), lines);
                assert!(harness.state().page == Page::Home);
            }
        }
        let tries = harness.state().home.place_of_tries();
        println!("tries of a map in the library: {}", tries.is_some());
        if let Some(place) = tries {
            let lines = harness.state().home.line_count();
            press(&mut harness, place);
            assert!(harness.state().home.line_count() > lines, "one click shows every try");
            std::thread::sleep(Duration::from_millis(600));
            let lines = harness.state().home.line_count();
            shot(&mut harness, "home-tries.png");
            press(&mut harness, place);
            assert_eq!(harness.state().home.line_count(), lines, "the second one does not hide them");
            assert!(harness.state().page == Page::Home);
        }
        let wheel = |harness: &mut Harness<App>, place: egui::Pos2| {
            harness.hover_at(place);
            harness.step();
            harness.event(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, -300.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::NONE,
            });
            for _ in 0..30 {
                harness.step();
            }
        };
        let notch = |harness: &mut Harness<App>, place: egui::Pos2, unit, delta: f32| {
            harness.hover_at(place);
            harness.step();
            harness.event(egui::Event::MouseWheel {
                unit,
                delta: vec2(0.0, delta),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::NONE,
            });
            for _ in 0..40 {
                harness.step();
            }
        };
        let (line, point) = (egui::MouseWheelUnit::Line, egui::MouseWheelUnit::Point);
        harness.state_mut().home.go_to_top();
        harness.step();
        for (unit, delta, expected) in [(line, -1.0, 120.0), (line, -2.0, 360.0), (point, -30.0, 390.0)] {
            notch(&mut harness, pos2(300.0, 500.0), unit, delta);
            let scrolled = harness.state().home.scrolled();
            assert!((scrolled - expected).abs() < 1.0, "the library is at {scrolled} instead of {expected}");
        }
        harness.state_mut().page = Page::Analyzer;
        let rate = session.rules.rate;
        harness.state().viewer.as_ref().unwrap().clock.seek(20_000.0);
        for (unit, delta, expected) in [(line, -1.0, 48.0), (point, -30.0, 36.0), (line, 2.0, -96.0)] {
            let time = |harness: &Harness<App>| harness.state().viewer.as_ref().unwrap().clock.now();
            let before = time(&harness);
            notch(&mut harness, pos2(650.0, 400.0), unit, delta);
            let moved = (time(&harness) - before) / rate;
            assert!((moved - expected).abs() < 0.1, "the replay moves {moved} instead of {expected}");
        }
        // With a key held, it changes something else.
        let turn =
            |harness: &mut Harness<App>, place: egui::Pos2, modifiers, (unit, delta): (_, f32), frames: usize| {
                harness.hover_at(place);
                harness.step();
                harness.input_mut().events.extend([
                    egui::Event::ModifiersChanged(modifiers),
                    egui::Event::MouseWheel {
                        unit,
                        delta: vec2(0.0, delta),
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Unknown,
                        modifiers,
                    },
                ]);
                harness.step();
                // The key is released while the movement still goes on.
                harness.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
                for _ in 0..frames {
                    harness.step();
                }
            };
        let state = |harness: &Harness<App>| {
            let viewer = harness.state().viewer.as_ref().unwrap();
            (viewer.key_window, viewer.clock.state().speed, harness.state().settings.volume)
        };
        let (stage, keys, bar) = (pos2(650.0, 400.0), pos2(650.0, 30.0), pos2(500.0, 860.0));
        let (ctrl, shift, alt) =
            (egui::Modifiers::CTRL | egui::Modifiers::COMMAND, egui::Modifiers::SHIFT, egui::Modifiers::ALT);
        let original = harness.state().settings.volume;
        harness.state_mut().settings.volume = 0.5;
        let is_playing = |harness: &Harness<App>| harness.state().viewer.as_ref().unwrap().clock.is_playing();
        harness.state().viewer.as_ref().unwrap().clock.set_speed(1.23);
        harness.state().viewer.as_ref().unwrap().toggle();
        for place in [stage, keys, bar] {
            let before = state(&harness);
            turn(&mut harness, place, shift, (line, 1.0), 40);
            let zoomed = state(&harness).0 / before.0;
            assert!((0.84..0.87).contains(&zoomed), "one step leaves {zoomed} of the keys");
            turn(&mut harness, place, ctrl, (line, 1.0), 40);
            assert!((state(&harness).1 - 1.28).abs() < 1e-6);
            turn(&mut harness, place, ctrl, (line, -1.0), 40);
            assert!((state(&harness).1 - 1.23).abs() < 1e-6);
            turn(&mut harness, place, alt, (line, -2.0), 40);
            assert_eq!(state(&harness).2, 0.4);
            // A touchpad needs some distance for each step.
            for expected in [0.4, 0.45, 0.45, 0.5] {
                turn(&mut harness, place, alt, (point, 20.0), 40);
                assert_eq!(state(&harness).2, expected);
            }
            let after = state(&harness);
            assert!((after.1, after.2) == (before.1, before.2), "{after:?} instead of {before:?}");
            harness.state_mut().viewer.as_mut().unwrap().key_window = before.0;
        }
        assert!(is_playing(&harness), "only the wheel alone pauses");
        turn(&mut harness, stage, ctrl, (line, 100.0), 1);
        assert_eq!(state(&harness).1, 4.0);
        turn(&mut harness, stage, ctrl, (line, -100.0), 1);
        assert_eq!(state(&harness).1, 0.25);
        harness.state().viewer.as_ref().unwrap().clock.set_speed(1.23);
        // Neither over the panel at the right nor over an open one.
        let before = state(&harness);
        for modifiers in [ctrl, shift, alt] {
            turn(&mut harness, pos2(1500.0, 500.0), modifiers, (line, 1.0), 40);
        }
        harness.state_mut().panel = Some(Panel::Settings);
        (0..60).for_each(|_| harness.step());
        for modifiers in [ctrl, shift, alt] {
            turn(&mut harness, pos2(300.0, 500.0), modifiers, (line, 1.0), 40);
        }
        harness.state_mut().panel = None;
        (0..60).for_each(|_| harness.step());
        assert_eq!(state(&harness), before);
        turn(&mut harness, stage, alt, (line, 1.0), 4);
        harness.render().unwrap().save(folder.join("wheel-volume.png")).unwrap();
        (0..80).for_each(|_| harness.step());
        harness.render().unwrap().save(folder.join("wheel-after.png")).unwrap();
        // The button still opens the menu, right after showing it.
        turn(&mut harness, stage, alt, (line, 1.0), 4);
        press(&mut harness, pos2(1540.0, 856.0));
        (0..80).for_each(|_| harness.step());
        assert!(egui::Popup::is_any_open(&harness.ctx));
        harness.render().unwrap().save(folder.join("wheel-opened.png")).unwrap();
        press(&mut harness, stage);
        press(&mut harness, pos2(1496.0, 856.0));
        turn(&mut harness, stage, alt, (line, 1.0), 4);
        harness.render().unwrap().save(folder.join("wheel-speed.png")).unwrap();
        press(&mut harness, stage);
        harness.state_mut().settings.volume = original;
        let viewer = harness.state().viewer.as_ref().unwrap();
        viewer.clock.set_speed(rate);
        viewer.clock.pause();
        harness.state_mut().page = Page::Home;
        harness.step();
        // What is typed goes to the search, from the first letter.
        let send = |harness: &mut Harness<App>, key: Key, text: &str, modifiers: egui::Modifiers| {
            // In the same frame, as they come from a real keyboard.
            harness.input_mut().events.extend([
                egui::Event::ModifiersChanged(modifiers),
                egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers },
                egui::Event::Text(text.into()),
            ]);
            harness.step();
            harness.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
            harness.step();
        };
        let release = |harness: &mut Harness<App>, key: Key| {
            let modifiers = egui::Modifiers::NONE;
            harness.event(egui::Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers });
            harness.step();
        };
        let none = egui::Modifiers::NONE;
        let searched = |harness: &Harness<App>| harness.state().home.searched().to_owned();
        harness.state_mut().page = Page::Analyzer;
        harness.step();
        harness.state_mut().go_home();
        harness.step();
        assert!(!harness.ctx.egui_wants_keyboard_input(), "nothing has the focus at first");
        for (key, text) in [(Key::A, "ñ"), (Key::Space, " "), (Key::Plus, "+"), (Key::Num1, "1")] {
            send(&mut harness, key, text, none);
            release(&mut harness, key);
        }
        assert_eq!(searched(&harness), "ñ +1");
        // Goes on at the end, wherever the cursor was.
        harness.key_press(Key::Home);
        harness.step();
        press(&mut harness, pos2(300.0, 700.0));
        assert!(!harness.ctx.egui_wants_keyboard_input());
        send(&mut harness, Key::B, "b", none);
        release(&mut harness, Key::B);
        harness.key_press(Key::Backspace);
        harness.step();
        send(&mut harness, Key::C, "c", none);
        release(&mut harness, Key::C);
        assert_eq!(searched(&harness), "ñ +1c");
        harness.key_press(Key::Escape);
        harness.step();
        assert_eq!(searched(&harness), "");
        send(&mut harness, Key::B, "b", egui::Modifiers::ALT);
        release(&mut harness, Key::B);
        // Not while something else is open.
        for (panel, help) in [(Some(Panel::Settings), false), (None, true)] {
            (harness.state_mut().panel, harness.state_mut().shows_help) = (panel, help);
            harness.step();
            send(&mut harness, Key::B, "b", none);
            release(&mut harness, Key::B);
        }
        harness.state_mut().shows_help = false;
        harness.step();
        press(&mut harness, pos2(1134.0, 30.0));
        assert!(egui::Popup::is_any_open(&harness.ctx));
        send(&mut harness, Key::B, "b", none);
        release(&mut harness, Key::B);
        harness.key_press(Key::Escape);
        harness.step();
        // Nor with a key that was already held in the analyzer.
        harness.state_mut().page = Page::Analyzer;
        harness.step();
        send(&mut harness, Key::X, "x", none);
        harness.state_mut().go_home();
        send(&mut harness, Key::X, "x", none);
        release(&mut harness, Key::X);
        assert_eq!(searched(&harness), "");
        assert!(!harness.ctx.egui_wants_keyboard_input());
        // The same button opens the settings in both screens.
        wheel(&mut harness, pos2(300.0, 500.0));
        let scrolled = harness.state().home.scrolled();
        assert!(scrolled > 0.0);
        press(&mut harness, pos2(90.0, 30.0));
        assert_eq!(harness.state().panel, Some(Panel::Settings));
        shot(&mut harness, "home-settings.png");
        wheel(&mut harness, pos2(300.0, 500.0));
        shot(&mut harness, "home-settings-scrolled.png");
        assert_eq!(harness.state().home.scrolled(), scrolled, "only the settings move");
        press(&mut harness, pos2(150.0, 30.0));
        assert_eq!(harness.state().panel, Some(Panel::Settings), "there is no third button here");
        press(&mut harness, pos2(90.0, 30.0));
        assert_eq!(harness.state().panel, None);
        press(&mut harness, pos2(30.0, 30.0));
        harness.step();
        harness.step();
        assert_eq!(harness.state().home.scrolled(), 0.0, "the house goes back to the top");
        for (size, name) in [(vec2(1100.0, 640.0), "home-small.png"), (vec2(780.0, 500.0), "home-tiny.png")] {
            harness.set_size(size);
            shot(&mut harness, name);
        }
        harness.state_mut().page = Page::Analyzer;
        harness.state_mut().page = Page::Home;
        harness.state_mut().home.filter_everything(true);
        for (size, name) in [(vec2(1000.0, 640.0), "home-filters.png"), (vec2(760.0, 480.0), "home-filters-tiny.png")] {
            harness.set_size(size);
            shot(&mut harness, name);
        }
        harness.state_mut().home.filter_everything(false);
        harness.state_mut().page = Page::Analyzer;
        for (size, name) in [
            (vec2(1100.0, 640.0), "small.png"),
            (vec2(760.0, 480.0), "tiny.png"),
            (vec2(1280.0, 720.0), "1280.png"),
            (vec2(1920.0, 1080.0), "1920.png"),
        ] {
            harness.set_size(size);
            shot(&mut harness, name);
        }
        harness.set_size(vec2(1600.0, 900.0));
        for (page, place, name) in [
            (Page::Analyzer, pos2(1579.0, 856.0), "menu.png"),
            (Page::Analyzer, pos2(1540.0, 856.0), "volume.png"),
            (Page::Analyzer, pos2(1503.0, 856.0), "speed.png"),
            (Page::Home, pos2(1134.0, 30.0), "home-menu.png"),
        ] {
            harness.state_mut().page = page;
            harness.step();
            press(&mut harness, place);
            shot(&mut harness, name);
            harness.key_press(Key::Escape);
            harness.step();
        }
        harness.state_mut().page = Page::Analyzer;
        harness.step();
        let before = harness.state().settings.timeline_marks;
        press(&mut harness, pos2(1450.0, 856.0));
        shot(&mut harness, "marks-menu.png");
        press(&mut harness, pos2(1400.0, 780.0));
        assert_eq!(harness.state().settings.timeline_marks[3], !before[3]);
        let hidden = harness.state().viewer.as_ref().unwrap().hidden;
        shot(&mut harness, "marks-hidden.png");
        press(&mut harness, pos2(1400.0, 780.0));
        assert_eq!(harness.state().settings.timeline_marks, before, "the menu stays open");
        harness.key_press(Key::Escape);
        harness.step();
        press(&mut harness, pos2(1406.0, 856.0));
        assert_ne!(harness.state().viewer.as_ref().unwrap().hidden, hidden);
        shot(&mut harness, "hidden.png");
        press(&mut harness, pos2(1406.0, 856.0));

        // The panels slide, so they are somewhere in between for a moment.
        press(&mut harness, pos2(150.0, 30.0));
        assert_eq!(harness.state().panel, Some(Panel::Recent));
        harness.render().expect("it can be drawn").save(folder.join("sliding.png")).unwrap();
        shot(&mut harness, "recent.png");
        let time = harness.state().viewer.as_ref().unwrap().clock.now();
        wheel(&mut harness, pos2(180.0, 500.0));
        shot(&mut harness, "recent-scrolled.png");
        assert_eq!(harness.state().viewer.as_ref().unwrap().clock.now(), time, "only the list moves");
        for _ in 0..6 {
            wheel(&mut harness, pos2(180.0, 500.0));
        }
        shot(&mut harness, "recent-end.png");
        assert!(harness.state().home.scores().len() > 33, "too few plays to see the end of the list");
        press(&mut harness, pos2(180.0, 778.0));
        assert!(harness.state().page == Page::Home && harness.state().panel.is_none());
        harness.state_mut().page = Page::Analyzer;
        harness.state_mut().panel = Some(Panel::Recent);
        // Opening one panel closes the other.
        press(&mut harness, pos2(90.0, 30.0));
        assert_eq!(harness.state().panel, Some(Panel::Settings));
        wheel(&mut harness, pos2(300.0, 500.0));
        shot(&mut harness, "settings-scrolled.png");
        assert_eq!(harness.state().viewer.as_ref().unwrap().clock.now(), time, "only the settings move");
        // The bar at the bottom still works.
        press(&mut harness, pos2(400.0, 850.0));
        assert_ne!(harness.state().viewer.as_ref().unwrap().clock.now(), time);
        assert_eq!(harness.state().panel, Some(Panel::Settings));
        press(&mut harness, pos2(150.0, 30.0));
        assert_eq!(harness.state().panel, Some(Panel::Recent));
        press(&mut harness, pos2(150.0, 30.0));
        assert_eq!(harness.state().panel, None);
        press(&mut harness, pos2(30.0, 30.0));
        assert!(harness.state().page == Page::Home);
        let first = harness.state().home.scores()[0].clone();
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        app.page = Page::Analyzer;
        app.panel = Some(Panel::Recent);
        app.arrive(first.replay, format!("{} [{}]", first.title, first.difficulty), Reaction::Load, &ctx);
        assert!(app.arrival.is_some(), "it does not replace what is being watched");
        shot(&mut harness, "arrival.png");
        press(&mut harness, pos2(180.0, 90.0));
        assert_eq!(harness.state().panel, None, "opening a play closes the panel");
    }
}
