//! Stream catalog and verified local games to the UI without blocking rendering.
use crate::{manifest::Manifest, registry::VerifiedIdentity};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc,
    },
};

pub(super) struct Game {
    pub manifest: Manifest,
    pub network: Option<(String, crate::server_selections::Selection)>,
    pub history: Option<crate::progress::Record>,
    pub data: Option<String>,
    pub roms: Option<Vec<String>>,
    pub built: bool,
    pub wasm_built: bool,
    pub notice: Option<String>,
    pub icon: Option<eframe::egui::ColorImage>,
    pub errors: Vec<String>,
}
pub(super) enum Update {
    Catalog {
        sources: Result<Vec<crate::catalog::sources::List>, String>,
        entries: Result<Vec<crate::catalog::Entry>, String>,
    },
    Game(Box<Game>),
    Rejected(String, String),
    Done(PathBuf, Result<(), String>),
}
struct Request {
    generation: u64,
    root: PathBuf,
    context: eframe::egui::Context,
}
struct Worker {
    requests: mpsc::Sender<Request>,
    results: mpsc::Receiver<(u64, Update)>,
}
type Emit<'a> = &'a mut dyn FnMut(Update) -> bool;
impl Worker {
    fn spawn(compute: impl Fn(&Path, Emit<'_>) + Send + 'static, latest: Arc<AtomicU64>) -> Self {
        let (requests, input) = mpsc::channel::<Request>();
        let (output, results) = mpsc::channel();
        std::thread::spawn(move || {
            while let Ok(mut request) = input.recv() {
                for newer in input.try_iter() {
                    request = newer;
                }
                let mut emit = |update| {
                    if latest.load(Ordering::Relaxed) != request.generation {
                        return false;
                    }
                    if output.send((request.generation, update)).is_err() {
                        return false;
                    }
                    request.context.request_repaint();
                    true
                };
                compute(&request.root, &mut emit);
            }
        });
        Self { requests, results }
    }
}
fn details(root: &Path, manifest: Manifest, identity: Option<VerifiedIdentity>) -> Game {
    let m = &manifest;
    let mut errors = Vec::new();
    let network =
        super::multiplayer::scope(m).and_then(|scope| {
            match crate::server_selections::load(root, m) {
                Ok(selection) => Some((scope, selection)),
                Err(error) => {
                    errors.push(format!("Unable to read multiplayer settings: {error:#}"));
                    None
                }
            }
        });
    let history = match crate::progress::load(root, &m.id, &m.creator_key) {
        Ok(record) => Some(record),
        Err(error) => {
            errors.push(format!("Unable to read play history: {error:#}"));
            None
        }
    };
    let data = crate::game_data::load(root, m)
        .ok()
        .flatten()
        .map(|path| path.to_string_lossy().into_owned());
    let roms = if m.requires_rom {
        match crate::rom_selections::load(root, m) {
            Ok(paths) => Some(paths),
            Err(error) => {
                errors.push(format!("Unable to read remembered ROM files: {error:#}"));
                None
            }
        }
    } else {
        None
    };
    let built = identity.as_ref().is_some_and(|identity| {
        crate::native::is_built_verified(root, m, identity).unwrap_or(false)
    });
    let wasm_built = identity
        .as_ref()
        .is_some_and(|identity| crate::port_host::wasm::is_built_verified(root, m, identity));
    let mut notice = None;
    let icon = (|| -> anyhow::Result<_> {
        let mut pkg = crate::archive::Package::open(&root.join(format!("{}.gamepkg", m.id)))?;
        if let Ok(bytes) = pkg.read("NOTICE") {
            if bytes.len() <= 65536 {
                notice = String::from_utf8(bytes).ok();
            }
        }
        let bytes = pkg.read("thumbnail.png")?;
        let mut reader =
            image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(512);
        limits.max_image_height = Some(512);
        limits.max_alloc = Some(4 * 1024 * 1024);
        reader.limits(limits);
        let icon = reader.decode()?.to_rgba8();
        anyhow::ensure!(
            icon.width() >= 16 && icon.height() >= 16,
            "placeholder thumbnail"
        );
        Ok(eframe::egui::ColorImage::from_rgba_unmultiplied(
            [icon.width() as usize, icon.height() as usize],
            icon.as_raw(),
        ))
    })()
    .ok();
    Game {
        manifest,
        network,
        history,
        data,
        roms,
        built,
        wasm_built,
        notice,
        icon,
        errors,
    }
}
fn inspect(root: &Path, emit: Emit<'_>) {
    if !emit(Update::Catalog {
        sources: crate::catalog::sources::lists(root).map_err(|e| format!("{e:#}")),
        entries: crate::catalog::entries(root).map_err(|e| format!("{e:#}")),
    }) {
        return;
    }
    let result = crate::registry::for_each_installed(root, true, |name, result| {
        emit(match result {
            Ok((manifest, identity)) => Update::Game(Box::new(details(root, manifest, identity))),
            Err(error) => Update::Rejected(name, format!("{error:#}")),
        })
    })
    .map_err(|e| format!("{e:#}"));
    emit(Update::Done(root.to_owned(), result));
}
#[derive(Default)]
pub(super) struct Scanner {
    worker: Option<Worker>,
    latest: Arc<AtomicU64>,
    generation: u64,
    pending: bool,
}
impl Scanner {
    pub fn invalidate(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.latest.store(self.generation, Ordering::Relaxed);
        self.pending = false;
    }
    pub fn request(&mut self, root: PathBuf, context: eframe::egui::Context) {
        self.invalidate();
        let worker = self
            .worker
            .get_or_insert_with(|| Worker::spawn(inspect, self.latest.clone()));
        self.pending = worker
            .requests
            .send(Request {
                generation: self.generation,
                root,
                context,
            })
            .is_ok();
    }
    pub fn pending(&self) -> bool {
        self.pending
    }
    pub fn poll(&mut self) -> Option<Update> {
        let worker = self.worker.as_ref()?;
        while let Ok((generation, update)) = worker.results.try_recv() {
            if generation == self.generation {
                if matches!(update, Update::Done(..)) {
                    self.pending = false;
                }
                return Some(update);
            }
        }
        None
    }
    #[cfg(test)]
    pub(super) fn with_compute(compute: impl Fn(&Path, Emit<'_>) + Send + 'static) -> Self {
        let mut scanner = Self::default();
        scanner.worker = Some(Worker::spawn(compute, scanner.latest.clone()));
        scanner
    }
}
