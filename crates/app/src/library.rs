//! Background work: listing plays, loading replays and watching for new ones.

use crate::audio::Song;
use crate::render::shapes::Picture;
use crate::session::Session;
use rewind_library::{Client, Folder, Score};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

pub type Clients = Arc<Vec<Box<dyn Client>>>;

pub enum News {
    Scores(Vec<Score>),
    /// Something is wrong with the folder at this position of the list.
    Problem(usize, String),
    /// A replay was just exported from one of the clients.
    Exported(PathBuf),
}

/// Lists the plays of every client, and again whenever they change.
pub struct Library {
    pub clients: Clients,
    pub news: Receiver<News>,
    stop: Arc<AtomicBool>,
}

impl Library {
    pub fn open(folders: &[Folder], ctx: egui::Context) -> Library {
        let (sender, news) = channel();
        let mut clients = Vec::new();
        let mut positions = Vec::new();
        for (n, folder) in folders.iter().enumerate().filter(|(_, f)| f.enabled) {
            match folder.open() {
                Ok(client) => {
                    clients.push(client);
                    positions.push(n);
                }
                Err(e) => {
                    let text = match folder.path.exists() {
                        true => format!("Could not open {}: {e}", folder.name),
                        false => format!("Folder not found: {}", folder.path.display()),
                    };
                    let _ = sender.send(News::Problem(n, text));
                }
            }
        }
        let clients: Clients = Arc::new(clients);
        let stop = Arc::new(AtomicBool::new(false));
        let watcher = Watcher { clients: clients.clone(), positions, sender, stop: stop.clone(), ctx };
        std::thread::spawn(move || watcher.run());
        Library { clients, news, stop }
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

struct Watcher {
    clients: Clients,
    /// Where each client is in the list of folders.
    positions: Vec<usize>,
    sender: Sender<News>,
    stop: Arc<AtomicBool>,
    ctx: egui::Context,
}

impl Watcher {
    fn run(self) {
        let mut newest_export = SystemTime::now();
        let mut seen = None;
        while !self.stop.load(Ordering::Relaxed) {
            let stamp: Vec<_> = self.clients.iter().flat_map(|c| c.watched()).map(|p| modified(&p)).collect();
            if seen.as_ref() != Some(&stamp) {
                self.list();
                seen = Some(stamp);
            }
            for client in self.clients.iter() {
                if let Some((time, path)) = newest_replay(&client.exports(), newest_export) {
                    newest_export = time;
                    self.send(News::Exported(path));
                }
            }
            std::thread::sleep(Duration::from_millis(1500));
        }
    }

    fn list(&self) {
        let mut scores = Vec::new();
        for (client, &position) in self.clients.iter().zip(&self.positions) {
            match client.scores() {
                Ok(found) => scores.extend(found),
                Err(e) => self.send(News::Problem(position, format!("Could not read {}: {e}", client.name()))),
            }
        }
        rewind_library::remove_copies(&mut scores);
        scores.sort_by_key(|s| std::cmp::Reverse(s.date));
        self.send(News::Scores(scores));
    }

    fn send(&self, news: News) {
        // Fails only when the interface is gone, and then nobody needs it.
        let _ = self.sender.send(news);
        self.ctx.request_repaint();
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn newest_replay(folder: &Path, after: SystemTime) -> Option<(SystemTime, PathBuf)> {
    std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "osr"))
        .filter_map(|p| Some((modified(&p)?, p)))
        .filter(|(time, _)| *time > after)
        .max()
}

pub enum Loaded {
    Session(Box<Session>),
    Song(Song),
    Picture(Arc<Picture>),
    /// The replay cannot be shown.
    Failed(String),
    /// Something is missing, but the replay can still be watched.
    Warning(String),
}

/// Loads a replay step by step, so that it can be watched before the song is decoded.
pub fn load(path: PathBuf, clients: Clients, ctx: egui::Context) -> Receiver<Loaded> {
    let (sender, receiver) = channel();
    std::thread::spawn(move || {
        let send = |loaded| {
            let sent = sender.send(loaded).is_ok();
            ctx.request_repaint();
            sent
        };
        let session = match Session::load(&path, &clients) {
            Ok(session) => session,
            Err(e) => {
                send(Loaded::Failed(e));
                return;
            }
        };
        let (audio, background) = (session.audio.clone(), session.background.clone());
        if !send(Loaded::Session(Box::new(session))) {
            return;
        }
        if let Some(picture) = background.and_then(|p| load_picture(&p))
            && !send(Loaded::Picture(Arc::new(picture)))
        {
            return;
        }
        match audio.ok_or("it is missing".to_owned()).and_then(|p| Song::decode(&p)) {
            Ok(song) => send(Loaded::Song(song)),
            Err(e) => send(Loaded::Warning(format!("The song cannot be played: {e}"))),
        };
    });
    receiver
}

/// What the home screen tells about a play before opening it.
pub enum Preview {
    Session(Box<Session>),
    /// The background, as it is and prepared to be drawn behind the notes.
    Picture(egui::ColorImage, Arc<Picture>),
    Failed(String),
}

pub fn preview(path: PathBuf, clients: Clients, ctx: egui::Context) -> Receiver<Preview> {
    const SIZE: [u32; 2] = [880, 496];
    let (sender, receiver) = channel();
    std::thread::spawn(move || {
        let session = match Session::load(&path, &clients) {
            Ok(session) => session,
            Err(e) => {
                let _ = sender.send(Preview::Failed(e));
                drop(sender);
                ctx.request_repaint();
                return;
            }
        };
        let background = session.background.clone();
        let _ = sender.send(Preview::Session(Box::new(session)));
        ctx.request_repaint();
        if let Some(image) = background.and_then(|p| open_image(&p)) {
            let sharp = image.resize_to_fill(SIZE[0], SIZE[1], image::imageops::FilterType::Triangle).to_rgba8();
            let still = egui::ColorImage::from_rgba_unmultiplied(SIZE.map(|v| v as usize), sharp.as_raw());
            // It is seen much smaller than the one of the analyzer, so it needs more blur to look the same.
            let _ = sender.send(Preview::Picture(still, Arc::new(picture(sharp, 5.4))));
        }
        // Closed before drawing again, to tell that there is nothing left.
        drop(sender);
        ctx.request_repaint();
    });
    receiver
}

/// The middle of an image, with exactly this size.
fn filling(image: image::DynamicImage, [width, height]: [u32; 2]) -> egui::ColorImage {
    let small = image.resize_to_fill(width, height, image::imageops::FilterType::Triangle).to_rgba8();
    egui::ColorImage::from_rgba_unmultiplied([width as usize, height as usize], small.as_raw())
}

fn load_picture(path: &Path) -> Option<Picture> {
    let image = open_image(path)?;
    // It is always dimmed, so more detail than this would not be noticed.
    let sharp = if image.width() > 1600 { image.thumbnail(1600, 1600) } else { image }.to_rgba8();
    Some(picture(sharp, 2.6))
}

fn picture(sharp: image::RgbaImage, blur: f32) -> Picture {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let small = image::imageops::thumbnail(&sharp, 480, (480 * sharp.height() / sharp.width()).max(1));
    let blurred = image::imageops::fast_blur(&small, blur);
    Picture { id: NEXT.fetch_add(1, Ordering::Relaxed), sharp, blurred }
}

fn open_image(path: &Path) -> Option<image::DynamicImage> {
    // osu!lazer's files have no extension, so the format has to come from the contents.
    let mut reader = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().ok()
}

/// Small versions of the backgrounds, made in other threads as they come into view.
pub struct Thumbnails {
    requests: Arc<Mutex<Vec<PathBuf>>>,
    wake: Sender<()>,
    results: Receiver<(PathBuf, Option<egui::ColorImage>)>,
}

pub const THUMBNAIL: [u32; 2] = [256, 128];

impl Thumbnails {
    pub fn new(ctx: egui::Context) -> Thumbnails {
        let requests: Arc<Mutex<Vec<PathBuf>>> = Default::default();
        let (wake, woken) = channel::<()>();
        let woken = Arc::new(Mutex::new(woken));
        let (sender, results) = channel();
        for _ in 0..2 {
            let (requests, woken, sender, ctx) = (requests.clone(), woken.clone(), sender.clone(), ctx.clone());
            std::thread::spawn(move || {
                while woken.lock().unwrap().recv().is_ok() {
                    // The latest request is the most likely to still be on screen.
                    let Some(path) = requests.lock().unwrap().pop() else { continue };
                    let image = rewind_library::background_image(&path).and_then(|p| open_image(&p));
                    let image = image.map(|i| filling(i, THUMBNAIL));
                    if sender.send((path, image)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
        }
        Thumbnails { requests, wake, results }
    }

    pub fn request(&self, path: PathBuf) {
        self.requests.lock().unwrap().push(path);
        let _ = self.wake.send(());
    }

    pub fn finished(&self) -> impl Iterator<Item = (PathBuf, Option<egui::ColorImage>)> {
        self.results.try_iter()
    }
}
