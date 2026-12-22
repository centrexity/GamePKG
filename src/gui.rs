use eframe::egui;
mod add_page;
mod app_updates;
mod drops;
mod game_colors;
mod game_page;
#[cfg(test)]
mod input;
mod library;
mod library_view;
pub(crate) mod linear_sprites;
mod multiplayer;
mod processes;
mod rom_picker;
#[cfg(test)]
mod source_input;
#[cfg(test)]
mod sprites;
mod storage;
mod theme;
#[cfg(test)]
mod window_control;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::mpsc,
};
enum Work {
    DataPicked(PathBuf, crate::manifest::Manifest, Option<PathBuf>),
    Launched(
        String,
        std::process::Child,
        Option<(String, crate::server_selections::Selection)>,
    ),
    NetworkSaved(String, crate::server_selections::Selection),
    Store(crate::store::Bundle),
    Preview(Vec<Vec<u8>>),
    Package(crate::manifest::Manifest),
    Update(crate::manifest::Manifest, tempfile::NamedTempFile),
    RomPicked(rom_picker::Selection),
    Message(String),
    NativeBuilt(String),
    AppRelease(Option<crate::app_updates::Release>),
    AppInstalled(PathBuf),
}
#[derive(Default)]
pub struct App {
    applied_settings: Option<crate::settings::Settings>,
    updates: crate::updates::Monitor,
    source: String,
    drop_notice: Option<String>,
    selected_game: Option<String>,
    steam_custom_root: Option<PathBuf>,
    rom_paths: HashMap<String, Vec<String>>,
    data_paths: HashMap<String, String>,
    network_drafts: HashMap<String, multiplayer::Draft>,
    launch_drafts: HashMap<String, crate::launch_options::LaunchOptions>,
    split_count: Option<u8>,
    rom_path: String,
    rom_game: Option<String>,
    rom_identity: Option<String>,
    additional_rom_paths: Vec<String>,
    library_filter: library_view::Filter,
    library_search: String,
    library_platform: usize,
    library_pagination: library_view::Pagination,
    show_add: bool,
    show_settings: bool,
    focus_memory_settings: bool,
    app_release: Option<crate::app_updates::Release>,
    app_installed: Option<PathBuf>,
    startup_app_check: Option<mpsc::Receiver<Result<Option<crate::app_updates::Release>, String>>>,
    app_update_notice: bool,
    app_update_error: Option<String>,
    registration: crate::registration::State,
    registration_code_open: bool,
    registration_code: String,
    registration_code_status: Option<String>,
    show_support: bool,
    support_copied: Option<String>,
    brand_icon: Option<egui::TextureHandle>,
    settings_draft: crate::settings::Settings,
    game_window: bool,
    game_processes: Vec<(String, std::process::Child)>,
    status: String,
    result: Option<mpsc::Receiver<Result<Work, String>>>,
    manifest: Option<crate::manifest::Manifest>,
    pending: Option<tempfile::NamedTempFile>,
    pending_store: Option<crate::store::Bundle>,
    installed: Vec<crate::manifest::Manifest>,
    rejected: Vec<(String, String)>,
    catalog: Vec<crate::catalog::Entry>,
    catalog_sources: Vec<crate::catalog::sources::List>,
    remove_list: Option<String>,
    loaded: bool,
    icons: HashMap<String, egui::TextureHandle>,
    package_notices: HashMap<String, String>,
    built: HashSet<String>,
    wasm_built: HashSet<String>,
    history: HashMap<String, crate::progress::Record>,
    usage: HashMap<String, crate::storage::Usage>,
    library_space: Option<crate::storage::Space>,
    library_scanner: library::Scanner,
    storage_scanner: storage::Scanner,
    preview: Option<(Vec<Vec<u8>>, std::time::Instant, egui::TextureHandle)>,
}
impl App {
    pub fn open_support(&mut self) {
        self.show_add = false;
        self.show_support = true;
        self.show_settings = false;
        self.preview = None;
        self.support_copied = None;
    }
    pub fn new() -> Self {
        let mut app = Self::default();
        match crate::settings::load() {
            Ok(settings) => {
                app.applied_settings = Some(settings.clone());
                app.settings_draft = settings;
            }
            Err(e) => app.status = format!("Unable to load settings: {e:#}"),
        }
        app.registration = match crate::registration::load() {
            Ok(state) => state,
            Err(error) => {
                eprintln!("Unable to load registration state: {error:#}");
                crate::registration::State::starting_at_installation()
            }
        };
        app.start_app_update_check();
        app
    }
    fn sync_rom_selection(&mut self, root: &std::path::Path) {
        let selected = self
            .installed
            .iter()
            .find(|m| m.requires_rom && Some(&m.id) == self.rom_game.as_ref());
        let identity = selected.and_then(|m| rom_identity(root, m));
        if identity != self.rom_identity {
            let paths = selected
                .map(|m| crate::rom_selections::load(root, m))
                .transpose();
            match paths {
                Ok(paths) => {
                    let mut paths = paths.unwrap_or_default().into_iter();
                    self.rom_path = paths.next().unwrap_or_default();
                    self.additional_rom_paths = paths.collect();
                }
                Err(error) => {
                    self.rom_path.clear();
                    self.additional_rom_paths =
                        vec![
                            String::new();
                            selected.map_or(0, |m| m.required_rom_count().saturating_sub(1))
                        ];
                    self.status = format!("Unable to load remembered ROM files: {error:#}");
                }
            }
            self.rom_identity = identity;
        }
        if selected.is_none() {
            self.rom_game = None;
            self.rom_path.clear();
            self.additional_rom_paths.clear();
        }
    }
    fn refresh(&mut self, ctx: &egui::Context) {
        match crate::registry::default_root() {
            Ok(root) => self.request_library(root, ctx),
            Err(error) => {
                self.catalog_sources.clear();
                self.catalog.clear();
                self.clear_library(Some(format!("Unable to read installed library: {error:#}")))
            }
        }
    }
    fn request_library(&mut self, root: PathBuf, ctx: &egui::Context) {
        self.storage_scanner.invalidate();
        self.library_scanner.request(root, ctx.clone());
    }
    fn library_loading(&self) -> bool {
        self.library_scanner.pending()
    }
    fn poll_library(&mut self, ctx: &egui::Context) {
        // Bound texture uploads and result processing per video frame.
        for _ in 0..8 {
            let Some(update) = self.library_scanner.poll() else {
                return;
            };
            match update {
                library::Update::Catalog { sources, entries } => {
                    match sources {
                        Ok(lists) => self.catalog_sources = lists,
                        Err(error) => {
                            self.catalog_sources.clear();
                            self.status = format!("Unable to read saved lists: {error}");
                        }
                    }
                    match entries {
                        Ok(entries) => self.catalog = entries,
                        Err(error) => {
                            self.catalog.clear();
                            self.status = format!("Unable to read catalog: {error}");
                        }
                    }
                    self.installed.clear();
                    self.rejected.clear();
                    self.icons.clear();
                    self.package_notices.clear();
                    self.built.clear();
                    self.wasm_built.clear();
                    self.rom_paths.clear();
                    self.data_paths.clear();
                    self.history.clear();
                    self.usage.clear();
                    self.library_space = None;
                }
                library::Update::Game(game) => {
                    let library::Game {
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
                    } = *game;
                    let id = manifest.id.clone();
                    if let Some((scope, selection)) = network {
                        self.network_drafts
                            .entry(scope)
                            .or_default()
                            .loaded(selection);
                    }
                    if let Some(record) = history {
                        self.history.insert(id.clone(), record);
                    }
                    if let Some(path) = data {
                        self.data_paths.insert(id.clone(), path);
                    }
                    if let Some(paths) = roms {
                        self.rom_paths.insert(id.clone(), paths);
                    }
                    if wasm_built {
                        self.wasm_built.insert(id.clone());
                    }
                    if built {
                        self.built.insert(id.clone());
                    }
                    if let Some(text) = notice {
                        self.package_notices.insert(id.clone(), text);
                    }
                    if let Some(icon) = icon {
                        self.icons.insert(
                            id.clone(),
                            ctx.load_texture(id, icon, egui::TextureOptions::LINEAR),
                        );
                    }
                    if !errors.is_empty() {
                        self.status = errors.join("\n");
                    }
                    self.installed.push(manifest);
                }
                library::Update::Rejected(name, error) => self.rejected.push((name, error)),
                library::Update::Done(root, result) => {
                    if let Err(error) = result {
                        self.clear_library(Some(format!(
                            "Unable to read installed library: {error}"
                        )));
                    } else {
                        let scopes: HashSet<String> = self
                            .installed
                            .iter()
                            .filter_map(multiplayer::scope)
                            .collect();
                        self.network_drafts.retain(|key, _| scopes.contains(key));
                        self.storage_scanner.request(
                            root.clone(),
                            self.installed.clone(),
                            ctx.clone(),
                        );
                        self.sync_rom_selection(&root);
                    }
                }
            }
            ctx.request_repaint();
        }
    }
    fn clear_library(&mut self, error: Option<String>) {
        self.library_scanner.invalidate();
        self.storage_scanner.invalidate();
        self.installed.clear();
        self.rom_identity = None;
        self.rom_game = None;
        self.rom_path.clear();
        self.additional_rom_paths.clear();
        self.history.clear();
        self.usage.clear();
        self.library_space = None;
        self.rejected.clear();
        self.icons.clear();
        self.package_notices.clear();
        self.built.clear();
        self.wasm_built.clear();
        if let Some(error) = error {
            self.status = error;
        }
    }
    fn inspect_package(&mut self, source: String, local: Option<PathBuf>) {
        self.manifest = None;
        self.pending = None;
        self.preview = None;
        match tempfile::NamedTempFile::new() {
            Ok(stage) => {
                let path = stage.path().to_owned();
                self.pending = Some(stage);
                self.begin(move || {
                    let mut output = std::fs::OpenOptions::new()
                        .write(true)
                        .truncate(true)
                        .open(&path)?;
                    if let Some(local) = local {
                        std::io::copy(
                            &mut crate::files::open_regular(&local, u64::MAX, true)?,
                            &mut output,
                        )?;
                    } else {
                        let download = crate::registry::download(&source)?;
                        std::io::copy(&mut download.reopen()?, &mut output)?;
                    }
                    drop(output);
                    crate::verify::verify_embedded(&mut crate::archive::Package::open(&path)?)
                });
            }
            Err(e) => self.status = format!("Unable to stage package: {e}"),
        }
    }
    fn begin(
        &mut self,
        task: impl FnOnce() -> anyhow::Result<crate::manifest::Manifest> + Send + 'static,
    ) {
        self.begin_work(move || task().map(Work::Package));
    }
    fn begin_work(&mut self, task: impl FnOnce() -> anyhow::Result<Work> + Send + 'static) {
        self.pending_store = None;
        let (tx, rx) = mpsc::channel();
        self.result = Some(rx);
        self.status = "Working…".into();
        std::thread::spawn(move || {
            let _ = tx.send(task().map_err(|e| format!("{e:#}")));
        });
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.poll_library(ctx);
        if let Some(snapshot) = self.storage_scanner.poll() {
            self.library_space = snapshot.space;
            self.usage = snapshot.usage;
        }
        let mut stopped = processes::poll(&mut self.game_processes);
        if stopped.exited {
            let previous_status = self.status.clone();
            self.refresh(ctx);
            if !stopped.errors.is_empty() && self.status != previous_status {
                stopped.errors.push(self.status.clone());
            }
        }
        if !stopped.errors.is_empty() {
            self.status = stopped.errors.join("\n");
        }
        if !self.game_processes.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        if !self.loaded {
            self.loaded = true;
            if !self.game_window {
                theme::install_click_cursor(ctx);
            }
            theme::apply(
                ctx,
                self.settings_draft.dark_mode,
                self.settings_draft.ui_scale_percent,
            );
            if !self.game_window {
                self.refresh(ctx);
            }
        }
        self.poll_app_update_check(ctx);
        if let Some(rx) = &self.result {
            match rx.try_recv() {
                Ok(result) => {
                    self.result = None;
                    match result {
                        Ok(Work::NativeBuilt(id)) => {
                            self.refresh(ctx);
                            self.status =
                                format!("Native build complete for {id}. Checking readiness…");
                        }
                        Ok(Work::AppRelease(release)) => {
                            self.status = if let Some(r) = &release {
                                format!("GamePKG {} is available.", r.version)
                            } else {
                                "GamePKG is up to date.".into()
                            };
                            self.app_release = release;
                        }
                        Ok(Work::AppInstalled(path)) => {
                            self.status = format!(
                                "Update installed at {}. Ready to restart.",
                                path.parent().unwrap_or(&path).display()
                            );
                            self.app_installed = Some(path);
                        }
                        Ok(Work::Launched(id, child, network)) => {
                            if let Some((scope, selection)) = network {
                                self.network_drafts.insert(scope, selection.into());
                            }
                            self.status = format!("Opened {id} in its own window.");
                            self.game_processes.push((id, child));
                        }
                        Ok(Work::NetworkSaved(scope, selection)) => {
                            self.network_drafts.insert(scope, selection.into());
                            self.status = "Multiplayer settings saved for the next launch.".into();
                            self.refresh(ctx);
                        }
                        Ok(Work::Store(bundle)) => {
                            self.preview = None;
                            self.manifest = None;
                            self.pending = None;
                            self.status = format!(
                                "Verified store: {} games. Review creators before installing.",
                                bundle.games().len()
                            );
                            self.pending_store = Some(bundle);
                        }
                        Ok(Work::Preview(frames)) => {
                            let texture = ctx.load_texture(
                                "game-preview",
                                egui::ColorImage::from_rgb([320, 240], &frames[0]),
                                egui::TextureOptions::LINEAR,
                            );
                            self.preview = Some((frames, std::time::Instant::now(), texture));
                            self.status = "Preview ready.".into();
                        }
                        Ok(Work::Package(m)) => {
                            self.show_add = false;
                            self.preview = None;
                            self.status = format!("Verified {} {}", m.id, m.version);
                            self.selected_game = Some(m.id.clone());
                            self.manifest = Some(m);
                            self.refresh(ctx);
                        }
                        Ok(Work::Update(m, file)) => {
                            self.preview = None;
                            self.status = format!(
                                "Package ready: {} {}. Review and install below.",
                                m.id, m.version
                            );
                            self.selected_game = Some(m.id.clone());
                            self.manifest = Some(m);
                            self.pending = Some(file);
                        }
                        Ok(Work::DataPicked(root, requested, path)) => {
                            self.status = (|| -> anyhow::Result<String> {
                                let Some(path) = path else {
                                    return Ok("Folder selection cancelled.".into());
                                };
                                anyhow::ensure!(
                                    std::fs::canonicalize(crate::registry::default_root()?)?
                                        == root,
                                    "The library changed. Choose the folder again."
                                );
                                let _change = crate::registry::LibraryChange::acquire(&root)?;
                                let current =
                                    crate::registry::installed_manifest(&root, &requested.id)?;
                                anyhow::ensure!(
                                    crate::game_data::identity(&current)?
                                        == crate::game_data::identity(&requested)?,
                                    "The game-data request changed. Choose the folder again."
                                );
                                crate::game_data::remember(&root, &current, &path)?;
                                let remembered = crate::game_data::load(&root, &current)?
                                    .ok_or_else(|| {
                                        anyhow::anyhow!("the game-data selection was not saved")
                                    })?;
                                self.data_paths
                                    .insert(current.id, remembered.to_string_lossy().into_owned());
                                Ok(
                                    "Game-data folder remembered. Original files stay read-only."
                                        .into(),
                                )
                            })()
                            .unwrap_or_else(|error| {
                                format!("Unable to select game data: {error:#}")
                            });
                        }
                        Ok(Work::RomPicked(selection)) => {
                            self.status = match self.apply_rom_pick(selection) {
                                Ok(true) => {
                                    "ROM file remembered. The original stays on your drive.".into()
                                }
                                Ok(false) => "ROM selection cancelled. Previous file kept.".into(),
                                Err(error) => format!("Unable to remember ROM file: {error:#}"),
                            };
                        }
                        Ok(Work::Message(message)) => {
                            self.status = message;
                            self.refresh(ctx);
                        }
                        Err(e) => {
                            self.status = format!("Failed: {e}");
                            self.manifest = None;
                            self.pending = None;
                        }
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.status = "Worker stopped.".into();
                    self.result = None;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100))
                }
            }
        }
        self.handle_drops(ctx);
        if let Some(notice) = self.drop_notice.clone() {
            egui::Window::new("File drop")
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.label(notice);
                    if ui.button("OK").clicked() {
                        self.drop_notice = None;
                    }
                });
        }
        if self.result.is_none() && !self.show_settings {
            if let (Some(settings), Ok(root)) =
                (&self.applied_settings, crate::registry::default_root())
            {
                self.updates.tick(
                    &root,
                    &self.installed,
                    settings.automatic_update_checks,
                    settings.update_interval_hours,
                    std::time::Instant::now(),
                );
                ctx.request_repaint_after(std::time::Duration::from_secs(
                    if self.updates.checking() { 1 } else { 60 },
                ));
            }
        }
        if self.brand_icon.is_none() {
            let icon = window_icon();
            self.brand_icon = Some(ctx.load_texture(
                "gamepkg-brand",
                egui::ColorImage::from_rgba_unmultiplied(
                    [icon.width as usize, icon.height as usize],
                    &icon.rgba,
                ),
                egui::TextureOptions::LINEAR,
            ));
        }
        egui::TopBottomPanel::top("navigation")
            .frame(
                egui::Frame::default()
                    .fill(ctx.style().visuals.window_fill)
                    .inner_margin(egui::Margin::symmetric(20, 6)),
            )
            .show(ctx, |ui| {
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if let Some(icon) = &self.brand_icon {
                        ui.image((icon.id(), egui::vec2(38.0, 38.0)));
                    }
                    ui.label(egui::RichText::new("GamePKG").size(23.0).strong());
                    ui.add_space(16.0);
                    if ui
                        .selectable_label(
                            !self.show_add && !self.show_settings && !self.show_support,
                            "Library",
                        )
                        .clicked()
                    {
                        self.show_add = false;
                        self.show_settings = false;
                        self.show_support = false;
                        self.close_game_page();
                        self.preview = None;
                    }
                    if ui
                        .add_enabled(
                            self.result.is_none(),
                            egui::SelectableLabel::new(self.show_settings, "Settings"),
                        )
                        .clicked()
                    {
                        self.show_add = false;
                        self.show_settings = true;
                        self.show_support = false;
                        self.preview = None;
                        match crate::settings::load() {
                            Ok(settings) => self.settings_draft = settings,
                            Err(e) => self.status = format!("Unable to load settings: {e:#}"),
                        }
                    }
                    if ui.selectable_label(self.show_support, "Support").clicked() {
                        self.open_support();
                    }
                });
                if let Some(text) = self.registration.banner(std::time::SystemTime::now()) {
                    let dark = ui.visuals().dark_mode;
                    let banner_fill = if dark {
                        egui::Color32::from_rgb(35, 32, 26)
                    } else {
                        egui::Color32::from_rgb(250, 240, 219)
                    };
                    let notice = if dark {
                        egui::Color32::from_rgb(232, 184, 112)
                    } else {
                        egui::Color32::from_rgb(121, 75, 9)
                    };
                    egui::Frame::NONE
                        .fill(banner_fill)
                        .corner_radius(5)
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(egui::RichText::new(text).size(13.0).color(notice));
                                ui.label(
                                    egui::RichText::new(
                                        "Registration is optional; trial play is never blocked.",
                                    )
                                    .size(12.0)
                                    .color(theme::muted(ui)),
                                );
                                if ui.button("Register").clicked() {
                                    ctx.open_url(egui::OpenUrl::new_tab(
                                        crate::support::details().registration_url.clone(),
                                    ));
                                }
                                if ui
                                    .button("Enter code")
                                    .on_hover_text("Enter registration code")
                                    .clicked()
                                {
                                    self.registration_code_open = true;
                                    self.registration_code_status = None;
                                }
                            });
                        });
                }
                ui.add_space(8.0);
            });
        if self.registration_code_open {
            egui::Window::new("Enter registration code")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label("Paste the registration code issued with your purchase.");
                    let response = ui.text_edit_singleline(&mut self.registration_code);
                    if response.lost_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter))
                    {
                        self.registration_code_status = Some(
                            "No code accepted. No registration service is configured yet."
                                .to_owned(),
                        );
                    }
                    if let Some(status) = &self.registration_code_status {
                        ui.label(
                            egui::RichText::new(status)
                                .color(egui::Color32::from_rgb(0xff, 0x9a, 0x8c)),
                        );
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Continue").clicked() {
                            self.registration_code_status = Some(
                                "No code accepted. No registration service is configured yet."
                                    .to_owned(),
                            );
                        }
                        if ui.button("Cancel").clicked() {
                            self.registration_code_open = false;
                            self.registration_code.clear();
                            self.registration_code_status = None;
                        }
                    });
                });
        }
        if self.show_support {
            if self.brand_icon.is_none() {
                let icon = window_icon();
                self.brand_icon = Some(ctx.load_texture(
                    "gamepkg-brand",
                    egui::ColorImage::from_rgba_unmultiplied(
                        [icon.width as usize, icon.height as usize],
                        &icon.rgba,
                    ),
                    egui::TextureOptions::LINEAR,
                ));
            }
            let support = crate::support::details();
            egui::CentralPanel::default().frame(egui::Frame::central_panel(&ctx.style()).inner_margin(20)).show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if let Some(icon) = &self.brand_icon {
                            ui.image((icon.id(), egui::vec2(88.0, 88.0)));
                        }
                        ui.vertical(|ui| {
                            ui.heading("Support GamePKG");
                            ui.label("Help build a safer way to share and play games.");
                        });
                    });
                    ui.add_space(20.0);
                    ui.label("Your support helps maintain the host, improve protections, and make GamePKG easier to use.");
                    ui.add_space(16.0);
                    ui.heading("PayPal");
                    if support.paypal_url.is_empty() {
                        ui.add_enabled(false, egui::Button::new("Support with PayPal"));
                        ui.weak("Details coming soon.");
                    } else {
                        ui.hyperlink_to("Support with PayPal", &support.paypal_url);
                    }
                    ui.add_space(16.0);
                    ui.heading("Crypto");
                    ui.label("Click an address to copy it.");
                    for (name, address) in [("Bitcoin", &support.bitcoin), ("Monero", &support.monero), ("Dogecoin", &support.dogecoin)] {
                        ui.group(|ui| {
                            ui.label(name);
                            if address.is_empty() {
                                ui.add_enabled(false, egui::Button::new("Copy address"));
                                ui.weak("Address coming soon.");
                            } else if ui.button(egui::RichText::new(address).monospace()).on_hover_text("Copy address").clicked() {
                                ctx.copy_text(address.clone());
                                self.support_copied = Some(format!("{name} address copied."));
                            }
                        });
                    }
                    if let Some(message) = &self.support_copied { ui.label(message); }
                    ui.add_space(20.0);
                    ui.heading("Mine with me");
                    ui.label("Join the GamePKG group on Simoleons.");
                    ui.hyperlink_to("Mine with me", &support.mining_url);
                });
            });
            return;
        }
        if self.show_settings {
            egui::CentralPanel::default().frame(egui::Frame::central_panel(&ctx.style()).inner_margin(20)).show(ctx,|ui| {
                ui.heading("Settings");
                ui.label("Choose how GamePKG stores, builds, and runs your games.");
                egui::ScrollArea::vertical().max_height((ui.available_height() - 110.0).max(100.0)).show(ui,|ui| {
                    self.app_update_controls(ui, ctx);
                    ui.heading("Library");
                    ui.label("Library folder (absolute path; leave empty for the default)");
                    ui.text_edit_singleline(&mut self.settings_draft.library_directory);
                    ui.label("Changing the folder opens another library. Existing games are not moved.");
                    if std::env::var_os("GAMEPKG_HOME").is_some() { ui.label("The current launch uses a library override. The saved folder applies when launched without that override."); }
                    if let Ok(root) = crate::registry::default_root() { ui.label(format!("Current library: {}",root.display())); }
                    ui.separator();ui.heading("Tor downloads");
                    ui.label("Local SOCKS proxy (IP:port)");ui.text_edit_singleline(&mut self.settings_draft.tor_proxy);
                    ui.label("Run Tor separately. Onion downloads never fall back to a direct connection.");
                    if std::env::var_os("GAMEPKG_TOR_PROXY").is_some() { ui.label("GAMEPKG_TOR_PROXY overrides this setting for the current launch."); }
                    ui.separator();ui.heading("Game resource ceilings");
                    let memory_control = ui.horizontal(|ui| { ui.label("Memory ceiling (MiB)");ui.add(egui::DragValue::new(&mut self.settings_draft.memory_ceiling_mib).range(1..=4096)) }).inner;
                    if self.focus_memory_settings { memory_control.scroll_to_me(Some(egui::Align::Center));self.focus_memory_settings=false; }
                    let mut watchdog_enabled = self.settings_draft.native_watchdog_seconds != 0;
                    if ui.checkbox(&mut watchdog_enabled,"Native frame-stall watchdog (diagnostic reports)").changed() {
                        self.settings_draft.native_watchdog_seconds = if watchdog_enabled { 30 } else { 0 };
                    }
                    if watchdog_enabled {
                        ui.horizontal(|ui| {
                            ui.label("Report after (seconds)");
                            ui.add(egui::DragValue::new(&mut self.settings_draft.native_watchdog_seconds).range(5..=600));
                        });
                    }
                    ui.label("Off by default. Supported standalone native games write a hang report if frames stop; they keep running. Loading or minimizing can trigger a report. Startup allows at least 60 seconds. Changes apply next launch.");
                    ui.checkbox(&mut self.settings_draft.native_crash_60fps,"60 FPS crash cameras (supported native games)")
                        .on_hover_text("Uses the game's full-rate camera path. Requires sustained 60 FPS to keep normal game speed.");
                    ui.label("On by default. Changes apply next launch.");
                    ui.checkbox(&mut self.settings_draft.render_limit_enabled,"Limit game render resolution");
                    ui.add_enabled_ui(self.settings_draft.render_limit_enabled,|ui| {
                        ui.horizontal(|ui| {
                            ui.label("Maximum width");ui.add(egui::DragValue::new(&mut self.settings_draft.render_max_width).range(320..=10000));
                            ui.label("Maximum height");ui.add(egui::DragValue::new(&mut self.settings_draft.render_max_height).range(200..=10000));
                        });
                    });
                    ui.label("Off uses the game window's native resolution. An enabled limit preserves the window's aspect ratio. Changes apply next launch.");
                    ui.label("Memory uses the lower of your ceiling and the signed game limit. These settings cannot raise a game's hard limit. Changes apply the next time you launch a game.");
                    ui.separator();ui.heading("Builds and appearance");
                    ui.add(egui::Slider::new(&mut self.settings_draft.ui_scale_percent,80..=160).step_by(10.0).text("Interface size (%)"));
                    ui.label("Larger text and controls apply when you save. Display scaling also follows your system settings.");
                    #[cfg(windows)]
                    {
                        ui.heading("Windows compiler");
                        ui.label("WSL 2 distribution name (leave both fields empty to disable)");
                        ui.text_edit_singleline(&mut self.settings_draft.windows_compiler_distribution);
                        ui.label("GamePKG compiler executable inside Linux");
                        ui.text_edit_singleline(&mut self.settings_draft.windows_compiler_executable);
                        ui.label("Use a configured Linux compiler with the same GamePKG version. Games still run in this Windows app after their build is verified.");
                    }
                    #[cfg(target_os = "linux")]
                    {
                        ui.label("Native tools folder (optional; empty uses installed libraries)");
                        ui.text_edit_singleline(&mut self.settings_draft.native_sysroot_directory);
                        ui.label("Use this for a separate native SDL2/Vulkan/glslang development installation.");
                        ui.label("Native source ports use the verified Clang 18 and lld-18 toolchain.");

                    }
                    egui::ComboBox::from_label("Renderer (restart app after changing)").selected_text(&self.settings_draft.renderer).show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.settings_draft.renderer,"vulkan".into(),"Vulkan");
                        ui.selectable_value(&mut self.settings_draft.renderer,"opengl".into(),"OpenGL");
                    });
                    ui.label(if cfg!(windows) { "Slang 2026.19 folder (optional)" } else { "Slang 2026.19 installation folder" });
                    ui.text_edit_singleline(&mut self.settings_draft.slang_directory);
                    if cfg!(windows) { ui.weak("Leave empty for automatic native shader setup. Shader compilation currently needs 64-bit Windows."); }
                    if std::env::var_os("GAMEPKG_SLANG_ROOT").is_some() { ui.weak("GAMEPKG_SLANG_ROOT overrides this folder for the current launch."); }
                    egui::ComboBox::from_label("Shader backend").selected_text(&self.settings_draft.shader_backend).show_ui(ui, |ui| {
                        for backend in ["spirv", "wgsl", "metal", "dxil", "glsl"] { ui.selectable_value(&mut self.settings_draft.shader_backend, backend.to_string(), backend); }
                    });
                    ui.label("Vulkan uses WGSL or SPIR-V for bounded texture fragment passes. OpenGL also supports GLSL. Other backends compile and cache shaders.");
                    if self.settings_draft.shader_backend == "dxil" {
                        ui.label(if cfg!(windows) { "DXC 1.9.2609 folder (optional)" } else { "DXC 1.9.2609 installation folder" });
                        ui.text_edit_singleline(&mut self.settings_draft.dxc_directory);
                        ui.label(if cfg!(windows) { "Leave empty for automatic DXIL compiler setup. DXIL compilation does not enable DXIL playback; use SPIR-V/WGSL for Vulkan or GLSL for OpenGL." } else { "Choose the pinned DXC installation. GamePKG verifies its compiler libraries before each build." });
                        if std::env::var_os("GAMEPKG_DXC_ROOT").is_some() { ui.label("GAMEPKG_DXC_ROOT overrides this folder for the current launch."); }
                    }
                    ui.separator();
                    ui.heading("Game source policy");
                    ui.label("Game packages cannot use Cargo dependencies. The host supplies the gamepkg API for input, files, drawing, shaders and audio.");
                    ui.separator();
                    ui.checkbox(&mut self.settings_draft.optimize_builds,"Optimize new builds");
                    ui.label("High optimization for this computer: level 3, native CPU tuning, and Rust link-time optimization.");
                    ui.label("Applies on Build/Rebuild; existing compiled games are kept.");
                    ui.horizontal(|ui| { ui.label("Cargo jobs while building games");ui.add(egui::DragValue::new(&mut self.settings_draft.build_cargo_jobs).range(1..=64)); });
                    ui.label("Lower values keep compilation from using every core and all available memory.");
                    ui.checkbox(&mut self.settings_draft.build_low_priority,"Build games at lower process priority");
                    ui.label("Keeps the desktop responsive while a compiler or linker runs.");
                    ui.checkbox(&mut self.settings_draft.dark_mode,"Dark appearance");
                    ui.separator(); ui.heading("Sound");
                    ui.checkbox(&mut self.settings_draft.mute_audio,"Mute game audio");
                    ui.checkbox(&mut self.settings_draft.allow_microphone,"Allow microphone for games that request it");
                    ui.add(egui::Slider::new(&mut self.settings_draft.audio_volume,0..=100).text("Volume"));
                    ui.label("Applies when you next play a game. Only games with audio permission can submit sound.");
                    ui.separator(); ui.heading("Updates");
                    ui.checkbox(&mut self.settings_draft.automatic_update_checks,"Check for game updates automatically");
                    ui.add(egui::Slider::new(&mut self.settings_draft.update_interval_hours,1..=168).text("Hours between checks"));
                    ui.label("Checks run while the library is open and idle. They download signed packages to verify updates, then discard the download. Review and install updates yourself. Turning checks off stops new requests; an active request may finish.");
                });
                    ui.separator();
                    let validation = self.settings_draft.validate();
                    if let Err(error) = &validation {
                        ui.colored_label(egui::Color32::from_rgb(240, 130, 100), error.to_string());
                    }
                    ui.horizontal_wrapped(|ui| {
                        if ui.add_enabled(validation.is_ok(), egui::Button::new("Save settings")).clicked() {
                            let result=crate::settings::path().and_then(|path|self.settings_draft.save(&path));
                            match result {
                                Ok(()) => {
                                    theme::apply(ctx, self.settings_draft.dark_mode, self.settings_draft.ui_scale_percent);
                                    self.applied_settings=Some(self.settings_draft.clone());
                                    if !self.settings_draft.check_app_updates_on_startup { self.startup_app_check=None; self.app_update_notice=false; }
                                    self.pending=None;self.pending_store=None;self.manifest=None;self.installed.clear();self.rejected.clear();self.catalog.clear();self.status="Settings saved.".into();self.refresh(ctx);
                                }
                                Err(e) => self.status=format!("Settings not saved: {e:#}"),
                            }
                        }
                        if ui.button("Cancel edits").clicked() { match crate::settings::load() { Ok(s) => {self.settings_draft=s;self.show_settings=false;} Err(e)=>self.status=format!("Unable to reload settings: {e:#}") } }
                        if ui.button("Reset form to defaults").clicked() {self.settings_draft=crate::settings::Settings::default();self.status="Defaults restored in the form. Save to apply.".into();}
                    });
                    ui.label(&self.status);
            });
            return;
        }
        if self.show_add {
            self.show_add_page(ctx);
            return;
        }
        if self.selected_game.is_some() {
            self.show_game_page(ctx);
            return;
        }
        egui::CentralPanel::default().frame(egui::Frame::central_panel(&ctx.style()).inner_margin(20)).show(ctx, |ui| {
            let scroll = egui::ScrollArea::vertical().id_salt("library-page");
            let scroll = if std::mem::take(&mut self.library_pagination.scroll_to_top) { scroll.vertical_scroll_offset(0.0) } else { scroll };
            scroll.show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.heading("Library");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add_enabled(self.result.is_none(), theme::primary("+ Add games")).clicked() { self.open_add_page(); }
                    if ui.add_enabled(self.result.is_none(), egui::Button::new("Refresh")).on_hover_text("Reload games and saved catalog lists").clicked() {
                        self.begin_work(|| {
                            let message = crate::registry::default_root().and_then(|root| crate::catalog::sources::refresh(&root))
                                .unwrap_or_else(|error| format!("Unable to refresh saved lists: {error:#}"));
                            Ok(Work::Message(message))
                        });
                    }
                });
            });
            let installed = self.installed.len();
            let ready = self.installed.iter().filter(|m| self.ready_to_play(m)).count();
            let size=self.library_space.map(|s|s.display_bytes()).unwrap_or_else(||"—".into());
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(format!("{installed} installed   ·   {ready} ready to play   ·   {size} storage")).color(theme::muted(ui)));
                if self.library_loading() { ui.spinner(); ui.label("Checking library…"); }
            });
            ui.add_space(12.0);
            self.library_filters(ui);
            let inspect = self.library_games(ui);
            let mut integrity = None;
            let mut migration_update = None;
            for (name, error) in &self.rejected {
                ui.colored_label(egui::Color32::from_rgb(240, 130, 100), format!("Unavailable package: {name}"));
                ui.label(error);
                if ui.add_enabled(self.result.is_none(), egui::Button::new("Check for compatible update")).clicked() { if let Some(id)=name.strip_suffix(".gamepkg") { migration_update=Some(id.to_owned()); } }
                if ui.add_enabled(self.result.is_none(), egui::Button::new("Restore verified copy / rebuild")).clicked() { if let Some(id)=name.strip_suffix(".gamepkg") { integrity=Some((id.to_owned(),true,None)); } }
                if ui.add_enabled(self.result.is_none() && self.source.trim().ends_with(".gamepkgstore") && std::path::Path::new(self.source.trim()).is_file(),egui::Button::new("Repair assets")).on_hover_text("Use the retained verified package and the original local store bundle entered on the Add page.").clicked() {if let Some(id)=name.strip_suffix(".gamepkg") {integrity=Some((id.to_owned(),true,Some(PathBuf::from(self.source.trim()))));}}
            }
            if !self.library_loading() && self.installed.is_empty() && self.catalog.is_empty() && self.rejected.is_empty() { ui.label("No games yet. Import a game list or install a package."); }
            if !self.status.is_empty() { ui.label(&self.status); }
            if let Some((id,fix,store)) = integrity {
                self.begin_work(move || { let root=crate::registry::default_root()?; Ok(Work::Message(if fix {crate::integrity::fix_with_store(&root,&id,store.as_deref())?} else {crate::integrity::check(&root,&id)?})) });
            }
            if let Some(id) = migration_update {
                self.begin_work(move || match crate::registry::check_update(&crate::registry::default_root()?, &id)? {
                    Some((m,file)) => Ok(Work::Update(m,file)),
                    None => Ok(Work::Message("No newer compatible package is available.".into())),
                });
            }
            if let Some(action)=inspect {
                match action {
                    library_view::LibraryAction::Details(id) => self.open_game_page(&id),
                    library_view::LibraryAction::Play(id) => {
                        self.open_game_page(&id);
                        if self.selected_game.as_deref()==Some(&id) && self.pending.is_none() && self.pending_store.is_none()
                            && self.installed.iter().find(|m|m.id==id).is_some_and(|m|self.ready_to_play(m))
                            && self.result.is_none() {
                            self.split_count=None;
                            self.launch_selected(id,true,None);
                        }
                    }
                }
            }
            ui.label(format!("Library storage used: {} (shared assets, caches, saves and play history included)", self.library_space.map(|s| s.details()).unwrap_or_else(|| if self.storage_scanner.pending() { "Calculating…".into() } else { "Unavailable".into() })));
            ui.separator(); ui.label(concat!("GamePKG ", env!("CARGO_PKG_VERSION")));
            ui.hyperlink_to("GamePKG • Apache 2.0", "https://gamepkg.com");
            });
        });
    }
}

pub fn window_icon() -> egui::IconData {
    let image = image::load_from_memory(include_bytes!("../html/assets/gamepkg-icon.png"))
        .expect("bundled GamePKG icon must be a valid PNG")
        .thumbnail(256, 256)
        .into_rgba8();
    egui::IconData {
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
    }
}

#[cfg(test)]
fn record_shutdown_error(failure: &mut Option<String>, detail: &str) {
    match failure {
        Some(primary) if primary.contains(detail) => {}
        Some(primary) => {
            primary.push_str("\nDuring shutdown: ");
            primary.push_str(detail);
        }
        None => *failure = Some(format!("Unable to finish the game session: {detail}")),
    }
}

// Bind remembered files to the library, creator, game and ROM requirements.
fn rom_identity(root: &std::path::Path, manifest: &crate::manifest::Manifest) -> Option<String> {
    let root = std::fs::canonicalize(root).ok()?;
    let data = serde_json::to_vec(&(root, crate::rom_selections::identity(manifest).ok()?)).ok()?;
    Some(crate::verify::digest(&data))
}

#[cfg(test)]
mod rom_selection_tests {
    use super::*;
    #[test]
    fn scope_survives_version_updates_but_changes_for_creators_and_libraries() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let mut m: crate::manifest::Manifest = toml::from_str(include_str!(
            "../tests/fixtures/legacy-minimal/manifest.toml"
        ))
        .unwrap();
        let first = rom_identity(a.path(), &m);
        m.version = "99.0.0".into();
        assert_eq!(first, rom_identity(a.path(), &m));
        assert_ne!(first, rom_identity(b.path(), &m));
        m.creator_key = "changed".into();
        assert_ne!(first, rom_identity(a.path(), &m));
    }
}

#[cfg(test)]
mod shutdown_error_tests {
    use super::record_shutdown_error;
    #[test]
    fn rendering_failure_is_preserved_and_not_mislabeled_as_history() {
        let detail = "The renderer exceeded your 100 ms tick deadline.";
        let original = format!("Game stopped: {detail}");
        let mut failure = Some(original.clone());
        record_shutdown_error(&mut failure, detail);
        assert_eq!(failure.as_deref(), Some(original.as_str()));
        record_shutdown_error(&mut failure, "Unable to save play history: disk full");
        assert_eq!(
            failure.unwrap(),
            format!("{original}\nDuring shutdown: Unable to save play history: disk full")
        );
    }
    #[test]
    fn shutdown_failure_alone_does_not_claim_history_failed() {
        let mut failure = None;
        record_shutdown_error(&mut failure, "renderer stopped");
        assert_eq!(
            failure.as_deref(),
            Some("Unable to finish the game session: renderer stopped")
        );
    }
}

#[cfg(test)]
mod async_library_tests {
    use super::*;
    use std::{
        sync::{mpsc, Arc, Mutex},
        time::{Duration, Instant},
    };

    #[test]
    fn catalog_and_verified_rows_arrive_before_remaining_packages_and_stale_results_are_ignored() {
        let (started, starts) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let released = Arc::new(Mutex::new(released));
        let manifest: crate::manifest::Manifest = toml::from_str(include_str!(
            "../tests/fixtures/legacy-minimal/manifest.toml"
        ))
        .unwrap();
        let id = manifest.id.clone();
        let compute = move |root: &std::path::Path,
                            emit: &mut dyn FnMut(library::Update) -> bool| {
            emit(library::Update::Catalog {
                sources: Ok(Vec::new()),
                entries: Ok(Vec::new()),
            });
            started.send(root.to_path_buf()).unwrap();
            released.lock().unwrap().recv().unwrap();
            if !emit(library::Update::Game(Box::new(library::Game {
                manifest: manifest.clone(),
                network: None,
                history: None,
                data: None,
                roms: None,
                built: false,
                wasm_built: false,
                notice: None,
                icon: None,
                errors: Vec::new(),
            }))) {
                return;
            }
            released.lock().unwrap().recv().unwrap();
            emit(library::Update::Rejected(
                "broken.gamepkg".into(),
                "signature mismatch".into(),
            ));
            emit(library::Update::Done(root.into(), Ok(())));
        };
        let mut app = App {
            library_scanner: library::Scanner::with_compute(compute),
            ..App::default()
        };
        let ctx = egui::Context::default();
        app.request_library("first".into(), &ctx);
        assert_eq!(
            starts.recv_timeout(Duration::from_secs(2)).unwrap(),
            PathBuf::from("first")
        );
        app.poll_library(&ctx);
        assert!(app.library_loading());
        assert!(app.installed.is_empty());
        app.request_library("discarded".into(), &ctx);
        app.request_library("current".into(), &ctx);
        release.send(()).unwrap();
        assert_eq!(
            starts.recv_timeout(Duration::from_secs(2)).unwrap(),
            PathBuf::from("current")
        );
        app.poll_library(&ctx);
        assert!(app.installed.is_empty());
        release.send(()).unwrap();
        let until = Instant::now() + Duration::from_secs(2);
        while app.installed.is_empty() {
            app.poll_library(&ctx);
            assert!(Instant::now() < until);
            std::thread::yield_now();
        }
        assert_eq!(app.installed[0].id, id);
        assert!(
            app.library_loading(),
            "verified rows must appear before the last package"
        );
        release.send(()).unwrap();
        while app.library_loading() {
            app.poll_library(&ctx);
            assert!(Instant::now() < until);
            std::thread::yield_now();
        }
        assert_eq!(
            app.rejected,
            vec![("broken.gamepkg".into(), "signature mismatch".into())]
        );
    }
}
