use super::{theme, App};
use eframe::egui::{self, RichText};

pub(super) struct Pagination {
    page: usize,
    per_page: usize,
    pub(super) scroll_to_top: bool,
}
impl Default for Pagination {
    fn default() -> Self {
        Self {
            page: 0,
            per_page: 20,
            scroll_to_top: false,
        }
    }
}
impl Pagination {
    fn reset(&mut self) {
        self.page = 0;
        self.scroll_to_top = true;
    }
    fn pages(&self, total: usize) -> usize {
        total.div_ceil(self.per_page).max(1)
    }
    fn clamp(&mut self, total: usize) {
        let page = self.page.min(self.pages(total) - 1);
        if page != self.page {
            self.page = page;
            self.scroll_to_top = true;
        }
    }
    fn controls(&mut self, ui: &mut egui::Ui, total: usize, top: bool) {
        if total <= 20 && total <= self.per_page {
            return;
        }
        ui.push_id(
            if top {
                "pagination-top"
            } else {
                "pagination-bottom"
            },
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    if top {
                        let previous_size = self.per_page;
                        egui::ComboBox::from_id_salt("page-size")
                            .selected_text(format!("{} per page", self.per_page))
                            .show_ui(ui, |ui| {
                                for size in [10, 20, 50, 100] {
                                    ui.selectable_value(
                                        &mut self.per_page,
                                        size,
                                        format!("{size} per page"),
                                    );
                                }
                            });
                        if previous_size != self.per_page {
                            self.reset();
                        }
                    }
                    let pages = self.pages(total);
                    if ui
                        .add_enabled(self.page > 0, egui::Button::new("Previous page"))
                        .clicked()
                    {
                        self.page -= 1;
                        self.scroll_to_top = true;
                        ui.ctx().request_repaint();
                    }
                    ui.label(format!("Page {} of {pages}", self.page + 1));
                    if ui
                        .add_enabled(self.page + 1 < pages, egui::Button::new("Next page"))
                        .clicked()
                    {
                        self.page += 1;
                        self.scroll_to_top = true;
                        ui.ctx().request_repaint();
                    }
                    let start = self.page * self.per_page;
                    ui.label(format!(
                        "Showing {}–{} of {total} games",
                        start + 1,
                        (start + self.per_page).min(total)
                    ));
                });
            },
        );
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Filter {
    #[default]
    All,
    Installed,
    Ready,
    NeedsBuild,
    NeedsRom,
    NotDownloaded,
}
impl Filter {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::All => "All statuses",
            Self::Installed => "Installed",
            Self::Ready => "Ready to play",
            Self::NeedsBuild => "Needs build",
            Self::NeedsRom => "Needs ROM",
            Self::NotDownloaded => "Not downloaded",
        }
    }
    fn matches(self, installed: bool, built: bool, ready: bool, needs_rom: bool) -> bool {
        match self {
            Self::All => true,
            Self::Installed => installed,
            Self::Ready => ready,
            Self::NeedsBuild => installed && !built,
            Self::NeedsRom => needs_rom,
            Self::NotDownloaded => !installed,
        }
    }
}

const PLATFORMS: &[&str] = &[
    "All platforms",
    "PC",
    "GB",
    "GC",
    "GEN",
    "N64",
    "PS1",
    "SNES",
    "XBOX",
    "Other",
];

fn platform(title: &str) -> &str {
    title
        .split_once(" - ")
        .map(|(prefix, _)| prefix)
        .filter(|prefix| PLATFORMS[1..PLATFORMS.len() - 1].contains(prefix))
        .unwrap_or("Other")
}

fn platform_matches(filter: usize, title: &str) -> bool {
    filter == 0
        || PLATFORMS
            .get(filter)
            .is_some_and(|name| *name == platform(title))
}

pub(super) enum LibraryAction {
    Details(String),
    Play(String),
}

impl App {
    fn needs_rom(&self, m: &crate::manifest::Manifest) -> bool {
        m.requires_rom
            && !self
                .rom_paths
                .get(&m.id)
                .is_some_and(|paths| crate::rom_selections::ready_for(m, paths))
    }
    pub(super) fn ready_to_play(&self, m: &crate::manifest::Manifest) -> bool {
        self.play_blockers(m).is_empty()
    }
    pub(super) fn library_filters(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            let search = ui.add(
                egui::TextEdit::singleline(&mut self.library_search)
                    .hint_text("Search games…")
                    .desired_width((ui.available_width() * 0.43).clamp(130.0, 380.0))
                    .margin(egui::Margin::symmetric(11, 7)),
            );
            if search.changed() {
                self.library_pagination.reset();
            }
            if !self.library_search.is_empty() && ui.button("Clear").clicked() {
                self.library_search.clear();
                self.library_pagination.reset();
                search.request_focus();
            }
            let old_platform = self.library_platform;
            egui::ComboBox::from_id_salt("library-platform")
                .width(125.0)
                .selected_text(PLATFORMS[self.library_platform])
                .show_ui(ui, |ui| {
                    for (index, name) in PLATFORMS.iter().enumerate() {
                        ui.selectable_value(&mut self.library_platform, index, *name);
                    }
                });
            if old_platform != self.library_platform {
                self.library_pagination.reset();
            }
            let previous = self.library_filter;
            egui::ComboBox::from_id_salt("library-status")
                .width(145.0)
                .selected_text(self.library_filter.label())
                .show_ui(ui, |ui| {
                    for filter in [
                        Filter::All,
                        Filter::Installed,
                        Filter::Ready,
                        Filter::NeedsBuild,
                        Filter::NeedsRom,
                        Filter::NotDownloaded,
                    ] {
                        ui.selectable_value(&mut self.library_filter, filter, filter.label());
                    }
                });
            if previous != self.library_filter {
                self.library_pagination.reset();
            }
        });
        ui.add_space(3.0);
    }

    pub(super) fn library_games(&mut self, ui: &mut egui::Ui) -> Option<LibraryAction> {
        let mut selected = None;
        let wide = ui.available_width() >= 930.0;
        let medium = ui.available_width() >= 670.0;
        let tiny = ui.available_width() < 460.0;
        let terms: Vec<_> = self
            .library_search
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        let checking = self.library_loading();
        let installed_ids: std::collections::HashSet<_> =
            self.installed.iter().map(|m| m.id.as_str()).collect();
        let mut entries: Vec<_> = self
            .installed
            .iter()
            .filter(|m| matches_search(&terms, &m.id, m.display_title(), m.description.as_deref()))
            .filter(|m| {
                platform_matches(
                    self.library_platform,
                    crate::port_labels::title(&m.id, m.display_title()),
                )
            })
            .filter_map(|m| {
                let built = self.built.contains(&m.id);
                let ready = self.ready_to_play(m);
                let needs_rom = !ready && self.needs_rom(m);
                self.library_filter
                    .matches(true, built, ready, needs_rom)
                    .then_some((
                        m.id.as_str(),
                        crate::port_labels::title(&m.id, m.display_title()),
                        m.version.as_str(),
                        if !crate::build_policy::supported(m.builtin_engine.as_deref()) {
                            "Migration needed"
                        } else if ready {
                            "Ready"
                        } else if needs_rom {
                            "Needs ROM"
                        } else if built {
                            "Needs setup"
                        } else {
                            "Not built"
                        },
                        true,
                    ))
            })
            .chain(
                self.catalog
                    .iter()
                    .filter(|e| !installed_ids.contains(e.id.as_str()))
                    .filter(|e| matches_search(&terms, &e.id, &e.title, e.description.as_deref()))
                    .filter(|e| {
                        platform_matches(
                            self.library_platform,
                            crate::port_labels::title(&e.id, &e.title),
                        )
                    })
                    .filter(|e| {
                        // The catalog does not establish whether a local copy exists.
                        if checking {
                            self.library_filter == Filter::All
                        } else {
                            self.library_filter.matches(
                                false,
                                false,
                                false,
                                e.requires_rom == Some(true),
                            )
                        }
                    })
                    .map(|e| {
                        (
                            e.id.as_str(),
                            crate::port_labels::title(&e.id, &e.title),
                            e.version.as_deref().unwrap_or("Unknown"),
                            if checking {
                                "Checking install…"
                            } else {
                                "Not downloaded"
                            },
                            false,
                        )
                    }),
            )
            .collect();
        entries.sort_by(|a, b| {
            a.1.to_lowercase()
                .cmp(&b.1.to_lowercase())
                .then_with(|| a.0.cmp(b.0))
        });
        let total = entries.len();
        self.library_pagination.clamp(total);
        self.library_pagination.controls(ui, total, true);
        // Same column geometry for header and every row; hide secondary metrics at narrow widths.
        let fixed = 40.0
            + if tiny { 0.0 } else { 126.0 }
            + 100.0
            + if medium { 66.0 } else { 0.0 }
            + if wide { 94.0 + 115.0 } else { 0.0 };
        let columns = 2 + usize::from(!tiny) + usize::from(medium) + 2 * usize::from(wide);
        let name_width =
            (ui.available_width() - fixed - (columns as f32 + 1.0) * 10.0 - 22.0).max(80.0);
        let cell = |ui: &mut egui::Ui, width: f32, text: &str, header: bool| {
            ui.allocate_ui_with_layout(
                egui::vec2(width, 22.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(width);
                    let text = RichText::new(text)
                        .size(if header { 12.0 } else { 13.0 })
                        .color(theme::muted(ui));
                    ui.label(text);
                },
            );
        };
        ui.label(
            RichText::new(format!("{total} games"))
                .color(theme::muted(ui))
                .size(13.0),
        );
        egui::Frame::NONE
            .fill(ui.visuals().window_fill)
            .inner_margin(egui::Margin::symmetric(10, 6))
            .corner_radius(5)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.allocate_exact_size(egui::vec2(40.0, 1.0), egui::Sense::hover());
                    cell(ui, name_width, "GAME", true);
                    if medium {
                        cell(ui, 66.0, "VERSION", true);
                    }
                    if !tiny {
                        cell(ui, 126.0, "STATUS", true);
                    }
                    if wide {
                        cell(ui, 94.0, "PLAYED", true);
                        cell(ui, 115.0, "STORAGE", true);
                    }
                    cell(ui, 100.0, "", true);
                });
            });
        ui.spacing_mut().item_spacing.y = 2.0;
        for (index, (id, title, version, status, installed)) in entries
            .into_iter()
            .skip(self.library_pagination.page * self.library_pagination.per_page)
            .take(self.library_pagination.per_page)
            .enumerate()
        {
            ui.push_id(id, |ui| {
                let fill = if index % 2 == 0 {
                    ui.visuals().window_fill
                } else {
                    ui.visuals().panel_fill
                };
                egui::Frame::NONE
                    .fill(fill)
                    .corner_radius(5)
                    .inner_margin(egui::Margin::symmetric(10, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.set_min_height(40.0);
                            let thumbnail = if let Some(icon) = self.icons.get(id) {
                                ui.add(
                                    egui::Image::new(icon)
                                        .fit_to_exact_size(egui::vec2(40.0, 40.0))
                                        .sense(egui::Sense::click()),
                                )
                            } else {
                                theme::cover(ui, id, 40.0)
                            };
                            if thumbnail.clicked() {
                                selected = Some(LibraryAction::Details(id.to_owned()));
                            }
                            let played = self
                                .history
                                .get(id)
                                .map(|r| crate::progress::duration(r.played_ms))
                                .unwrap_or_else(|| "—".into());
                            let storage = self
                                .usage
                                .get(id)
                                .map(|u| u.space().label())
                                .unwrap_or_else(|| "—".into());
                            ui.allocate_ui_with_layout(
                                egui::vec2(name_width, 40.0),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    ui.set_min_width(name_width);
                                    ui.spacing_mut().item_spacing.y = 1.0;
                                    let name = ui.add(
                                        egui::Button::new(RichText::new(title).strong().size(15.0))
                                            .frame(false)
                                            .wrap(),
                                    );
                                    if name
                                        .on_hover_text(format!(
                                            "{id} · v{version}
Played: {played}
Storage: {storage}"
                                        ))
                                        .clicked()
                                    {
                                        selected = Some(LibraryAction::Details(id.to_owned()));
                                    }
                                    if tiny {
                                        theme::status(ui, status, status == "Ready", !installed);
                                    } else if !medium {
                                        ui.small(format!("v{version}"));
                                    }
                                },
                            );
                            if medium {
                                cell(ui, 66.0, version, false);
                            }
                            if !tiny {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(126.0, 26.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.set_min_width(126.0);
                                        theme::status(ui, status, status == "Ready", !installed);
                                    },
                                );
                            }
                            if wide {
                                cell(ui, 94.0, &played, false);
                                cell(ui, 115.0, &storage, false);
                            }
                            let button = if status == "Ready" {
                                theme::primary("Play")
                            } else {
                                egui::Button::new(if !installed { "View" } else { "Set up" })
                                    .min_size(egui::vec2(96.0, 32.0))
                            };
                            if ui
                                .add_enabled(
                                    self.result.is_none() && status != "Checking install…",
                                    button,
                                )
                                .clicked()
                            {
                                selected = Some(if status == "Ready" {
                                    LibraryAction::Play(id.to_owned())
                                } else {
                                    LibraryAction::Details(id.to_owned())
                                });
                            }
                        });
                    });
            });
        }
        self.library_pagination.controls(ui, total, false);
        if total == 0 && (!self.installed.is_empty() || !self.catalog.is_empty()) {
            ui.label("No games match your search and filters.");
        }
        selected
    }
}

fn matches_search(terms: &[String], id: &str, title: &str, description: Option<&str>) -> bool {
    if terms.is_empty() {
        return true;
    }
    let text = format!(
        "{id}\n{title}\n{}\n{}",
        crate::port_labels::title(id, title),
        description.unwrap_or_default()
    )
    .to_lowercase();
    terms.iter().all(|term| text.contains(term))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn platform_filter_handles_known_and_unknown() {
        assert!(platform_matches(1, "PC - DOOM"));
        assert!(!platform_matches(2, "PC - DOOM"));
        assert!(platform_matches(9, "Third-party title"));
        assert!(platform_matches(0, "Third-party title"));
    }
    #[test]
    fn search_accepts_platform_and_original_title() {
        let id = "com.gamepkg.doom";
        assert!(matches_search(
            &["pc".into(), "doom".into()],
            id,
            "Classic shooter",
            None
        ));
        assert!(matches_search(
            &["classic".into()],
            id,
            "Classic shooter",
            None
        ));
        assert!(!matches_search(
            &["snes".into()],
            id,
            "Classic shooter",
            None
        ));
    }
}
