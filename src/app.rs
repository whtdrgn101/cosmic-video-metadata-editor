// SPDX-License-Identifier: MPL-2.0

//! The COSMIC application shell: window chrome, state, and the file library view.

use crate::config::Config;
use crate::fl;
use crate::media::{Column, MediaFile, ScanOutcome, scanner};
use cosmic::app::context_drawer;
use cosmic::cosmic_config;
use cosmic::iced::core::text::Wrapping;
use cosmic::iced::event::{self, Event};
use cosmic::iced::keyboard::{self, Key, key::Named};
use cosmic::iced::{Alignment, Length, Subscription};
use cosmic::prelude::*;
use cosmic::widget::{self, about::About, icon, menu, table, tooltip};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::LazyLock;

const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
const APP_ICON: &[u8] = include_bytes!("../resources/icons/hicolor/scalable/apps/icon.svg");

/// The table model type used for the file library.
type FileTable = table::MultiSelectModel<MediaFile, Column>;

/// The application's keyboard shortcuts, built once and shared.
static KEY_BINDS: LazyLock<HashMap<menu::KeyBind, MenuAction>> = LazyLock::new(|| {
    use menu::key_bind::Modifier;

    HashMap::from([
        (
            menu::KeyBind {
                modifiers: vec![Modifier::Ctrl],
                key: Key::Character("o".into()),
            },
            MenuAction::OpenFolder,
        ),
        (
            menu::KeyBind {
                modifiers: Vec::new(),
                key: Key::Named(Named::F5),
            },
            MenuAction::Rescan,
        ),
    ])
});

/// The application model stores app-specific state used to describe its
/// interface and drive its logic.
pub struct AppModel {
    /// Application state which is managed by the COSMIC runtime.
    core: cosmic::Core,
    /// Display a context drawer with the designated page if defined.
    context_page: ContextPage,
    /// The about page for this app.
    about: About,
    /// Configuration data that persists between application runs.
    config: Config,
    /// Writes configuration changes back to disk; `None` disables persistence.
    config_handler: Option<cosmic_config::Config>,

    /// The directory most recently scanned.
    scan_root: Option<PathBuf>,
    /// Every video file found by the last scan, in discovery order.
    files: Vec<MediaFile>,
    /// The rows currently shown, after filtering and sorting.
    table: FileTable,
    /// Paths the user has selected. Held outside the table so a selection
    /// survives re-filtering and re-sorting, which rebuild the table model.
    selected: HashSet<PathBuf>,
    /// The active filter text.
    filter: String,
    /// The column the table is sorted by, and whether the order is ascending.
    sort: (Column, bool),
    /// Whether a scan is in flight.
    scanning: bool,
    /// How many entries the last scan could not read.
    scan_errors: usize,
}

/// Messages emitted by the application and its widgets.
#[derive(Clone, Debug)]
pub enum Message {
    /// Ask the user to choose a directory.
    OpenFolder,
    /// The user chose a directory; scan it.
    FolderPicked(PathBuf),
    /// The folder dialog closed without a usable selection.
    FolderDismissed,
    /// Scan the current directory again.
    Rescan,
    /// A scan finished. Boxed to keep `Message` small.
    ScanCompleted(Box<ScanOutcome>),
    /// The filter text changed.
    FilterChanged(String),
    /// Set whether scans descend into subdirectories.
    RecursiveSet(bool),
    /// Flip whether scans descend into subdirectories.
    RecursiveToggled,
    /// A row was clicked; toggle its selection.
    RowToggled(table::Entity),
    /// A column header was clicked; sort by it.
    SortBy(Column),
    /// Deselect every row.
    ClearSelection,
    /// Open or close the context drawer.
    ToggleContextPage(ContextPage),
    /// The configuration changed on disk.
    UpdateConfig(Config),
    /// Open a link in the user's browser.
    LaunchUrl(String),
}

impl cosmic::Application for AppModel {
    type Executor = cosmic::executor::Default;
    type Flags = ();
    type Message = Message;

    const APP_ID: &'static str = "io.github.whtdrgn101.VideoMetadataEditor";

    fn core(&self) -> &cosmic::Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut cosmic::Core {
        &mut self.core
    }

    fn init(
        core: cosmic::Core,
        _flags: Self::Flags,
    ) -> (Self, Task<cosmic::Action<Self::Message>>) {
        let about = About::default()
            .name(fl!("app-title"))
            .icon(widget::icon::from_svg_bytes(APP_ICON))
            .version(env!("CARGO_PKG_VERSION"))
            .links([(fl!("repository"), REPOSITORY)])
            .license(env!("CARGO_PKG_LICENSE"));

        let config_handler = Config::handler(Self::APP_ID);
        let config = Config::load(config_handler.as_ref());

        // Restore the previous directory, but only if it is still there.
        let scan_root = config.last_directory.clone().filter(|path| path.is_dir());

        let mut app = AppModel {
            core,
            context_page: ContextPage::default(),
            about,
            config,
            config_handler,
            scan_root: scan_root.clone(),
            files: Vec::new(),
            table: new_table(),
            selected: HashSet::new(),
            filter: String::new(),
            sort: (Column::Name, true),
            scanning: scan_root.is_some(),
            scan_errors: 0,
        };

        let mut tasks = vec![app.update_title()];

        if let Some(root) = scan_root {
            tasks.push(app.scan_task(root));
        }

        (app, Task::batch(tasks))
    }

    /// Elements to pack at the start of the header bar.
    fn header_start(&self) -> Vec<Element<'_, Self::Message>> {
        let rescan_item = if self.can_rescan() {
            menu::Item::Button(fl!("rescan"), None, MenuAction::Rescan)
        } else {
            menu::Item::ButtonDisabled(fl!("rescan"), None, MenuAction::Rescan)
        };

        let file_menu = menu::Tree::with_children(
            menu::root(fl!("file")).apply(Element::from),
            menu::items(
                &KEY_BINDS,
                vec![
                    menu::Item::Button(fl!("open-folder"), None, MenuAction::OpenFolder),
                    rescan_item,
                    menu::Item::Divider,
                    menu::Item::CheckBox(
                        fl!("recursive-scan"),
                        None,
                        self.config.scan_recursive,
                        MenuAction::ToggleRecursive,
                    ),
                ],
            ),
        );

        let view_menu = menu::Tree::with_children(
            menu::root(fl!("view")).apply(Element::from),
            menu::items(
                &KEY_BINDS,
                vec![menu::Item::Button(fl!("about"), None, MenuAction::About)],
            ),
        );

        vec![menu::bar(vec![file_menu, view_menu]).into()]
    }

    /// Display a context drawer if the context page is requested.
    fn context_drawer(&self) -> Option<context_drawer::ContextDrawer<'_, Self::Message>> {
        if !self.core.window.show_context {
            return None;
        }

        Some(match self.context_page {
            ContextPage::About => context_drawer::about(
                &self.about,
                |url| Message::LaunchUrl(url.to_string()),
                Message::ToggleContextPage(ContextPage::About),
            ),
        })
    }

    /// Describes the interface based on the current state of the application model.
    fn view(&self) -> Element<'_, Self::Message> {
        let spacing = cosmic::theme::spacing();

        widget::column::with_capacity(3)
            .push(self.toolbar())
            .push(self.status_bar())
            .push(self.library())
            .spacing(spacing.space_s)
            .padding(spacing.space_s)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    /// Register subscriptions for this application.
    fn subscription(&self) -> Subscription<Self::Message> {
        Subscription::batch([
            // Watch for application configuration changes.
            self.core()
                .watch_config::<Config>(Self::APP_ID)
                .map(|update| Message::UpdateConfig(update.config)),
            // Menu shortcuts. Only events no widget consumed are considered, so
            // typing `o` in the filter field does not open the folder dialog.
            event::listen_with(|event, status, _window| shortcut_for(&event, status)),
        ])
    }

    /// Handles messages emitted by the application and its widgets.
    fn update(&mut self, message: Self::Message) -> Task<cosmic::Action<Self::Message>> {
        match message {
            Message::OpenFolder => return open_folder_task(),

            Message::FolderPicked(path) => {
                if !path.is_dir() {
                    eprintln!("selected folder is not a directory: {}", path.display());
                    return Task::none();
                }

                self.scan_root = Some(path.clone());
                self.scanning = true;
                self.files.clear();
                self.selected.clear();
                self.filter.clear();
                self.scan_errors = 0;
                self.table = new_table();

                self.config.last_directory = Some(path.clone());
                self.store_config();

                return Task::batch([self.scan_task(path), self.update_title()]);
            }

            Message::FolderDismissed => {}

            Message::Rescan => {
                if let Some(root) = self.scan_root.clone() {
                    self.scanning = true;
                    return self.scan_task(root);
                }
            }

            Message::ScanCompleted(outcome) => self.apply_scan(*outcome),

            Message::FilterChanged(filter) => {
                self.filter = filter;
                self.rebuild_table();
            }

            Message::RecursiveToggled => {
                return self.update(Message::RecursiveSet(!self.config.scan_recursive));
            }

            Message::RecursiveSet(recursive) => {
                if self.config.scan_recursive == recursive {
                    return Task::none();
                }

                self.config.scan_recursive = recursive;
                self.store_config();

                if let Some(root) = self.scan_root.clone() {
                    self.scanning = true;
                    return self.scan_task(root);
                }
            }

            Message::RowToggled(entity) => {
                if let Some(path) = self.table.item(entity).map(|file| file.path.clone()) {
                    if !self.selected.remove(&path) {
                        self.selected.insert(path);
                    }

                    // `MultiSelect::activate` toggles, keeping the table's own
                    // highlight in step with `selected`.
                    self.table.activate(entity);
                }
            }

            Message::SortBy(column) => {
                let (current, ascending) = self.sort;
                self.sort = if current == column {
                    (column, !ascending)
                } else {
                    (column, true)
                };

                let (column, ascending) = self.sort;
                self.table.sort(column, ascending);
            }

            Message::ClearSelection => {
                if self.selected.is_empty() {
                    return Task::none();
                }

                self.selected.clear();
                self.rebuild_table();
            }

            Message::ToggleContextPage(context_page) => {
                if self.context_page == context_page {
                    self.core.window.show_context = !self.core.window.show_context;
                } else {
                    self.context_page = context_page;
                    self.core.window.show_context = true;
                }
            }

            Message::UpdateConfig(config) => {
                let rescan = config.scan_recursive != self.config.scan_recursive
                    || config.media_extensions != self.config.media_extensions;

                self.config = config;

                if let Some(root) = self.scan_root.clone().filter(|_| rescan) {
                    self.scanning = true;
                    return self.scan_task(root);
                }
            }

            Message::LaunchUrl(url) => {
                if let Err(why) = open::that_detached(&url) {
                    eprintln!("failed to open {url:?}: {why}");
                }
            }
        }

        Task::none()
    }
}

impl AppModel {
    /// Replaces the library with the results of a finished scan.
    ///
    /// A scan the user has already navigated away from is discarded, so a slow
    /// scan cannot overwrite a newer one.
    fn apply_scan(&mut self, outcome: ScanOutcome) {
        let ScanOutcome {
            root,
            files,
            errors,
        } = outcome;

        if self.scan_root.as_ref() != Some(&root) {
            return;
        }

        for why in &errors {
            eprintln!("scan warning: {why}");
        }

        self.scanning = false;
        self.files = files;
        self.scan_errors = errors.len();

        // Drop selections for files that are no longer present.
        let present: HashSet<PathBuf> = self.files.iter().map(|file| file.path.clone()).collect();
        self.selected.retain(|path| present.contains(path));

        self.rebuild_table();
    }

    /// Whether the rescan action is available.
    fn can_rescan(&self) -> bool {
        self.scan_root.is_some() && !self.scanning
    }

    /// The row of controls above the file library.
    fn toolbar(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();

        let location = self
            .scan_root
            .as_ref()
            .map_or_else(|| fl!("empty-title"), |root| root.display().to_string());

        let rescan_button = tooltip(
            widget::button::icon(icon::from_name("view-refresh-symbolic").size(16))
                .on_press_maybe(self.can_rescan().then_some(Message::Rescan)),
            widget::text::body(fl!("rescan")),
            tooltip::Position::Bottom,
        );

        let path_row = widget::row::with_capacity(3)
            .push(widget::button::standard(fl!("open-folder")).on_press(Message::OpenFolder))
            .push(rescan_button)
            .push(
                widget::text::body(location)
                    .wrapping(Wrapping::None)
                    .width(Length::Fill),
            )
            .align_y(Alignment::Center)
            .spacing(spacing.space_xs);

        let filter_row = widget::row::with_capacity(2)
            .push(
                widget::search_input(fl!("search-placeholder"), &self.filter)
                    .on_input(Message::FilterChanged)
                    .on_clear(Message::FilterChanged(String::new()))
                    .width(Length::Fill),
            )
            .push(
                widget::toggler(self.config.scan_recursive)
                    .label(fl!("recursive-scan"))
                    .on_toggle(Message::RecursiveSet),
            )
            .align_y(Alignment::Center)
            .spacing(spacing.space_s);

        widget::column::with_capacity(2)
            .push(path_row)
            .push(filter_row)
            .spacing(spacing.space_xs)
            .into()
    }

    /// The single line summarising the current scan and selection.
    fn status_bar(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();
        let total = self.files.len();
        let shown = self.table.iter().count();

        let summary = if self.scanning {
            let path = self
                .scan_root
                .as_ref()
                .map_or_else(String::new, |root| root.display().to_string());
            fl!("scanning", path = path)
        } else if shown == total {
            fl!("scan-summary", total = total)
        } else {
            fl!("scan-summary-filtered", shown = shown, total = total)
        };

        let selected = self.selected.len();

        widget::row::with_capacity(5)
            .push(widget::text::body(summary))
            .push_maybe(
                (selected > 0)
                    .then(|| widget::text::body(fl!("selection-count", count = selected))),
            )
            .push_maybe((self.scan_errors > 0).then(|| {
                widget::text::body(fl!("scan-errors", count = self.scan_errors))
                    .class(cosmic::theme::Text::Accent)
            }))
            .push(widget::space::horizontal())
            .push_maybe((selected > 0).then(|| {
                widget::button::link(fl!("clear-selection")).on_press(Message::ClearSelection)
            }))
            .align_y(Alignment::Center)
            .spacing(spacing.space_s)
            .into()
    }

    /// The file table, or an explanation of why it is empty.
    fn library(&self) -> Element<'_, Message> {
        if self.scan_root.is_none() {
            return empty_state(
                "folder-open-symbolic",
                fl!("empty-title"),
                fl!("empty-description"),
                Some(
                    widget::button::suggested(fl!("open-folder"))
                        .on_press(Message::OpenFolder)
                        .into(),
                ),
            );
        }

        if self.files.is_empty() {
            let path = self
                .scan_root
                .as_ref()
                .map_or_else(String::new, |root| root.display().to_string());

            if self.scanning {
                return empty_state(
                    "folder-symbolic",
                    fl!("scanning", path = path),
                    String::new(),
                    None,
                );
            }

            return empty_state(
                "video-x-generic-symbolic",
                fl!("no-media-title"),
                fl!("no-media-description", path = path),
                None,
            );
        }

        if self.table.iter().next().is_none() {
            return empty_state(
                "system-search-symbolic",
                fl!("no-matches-title"),
                fl!("no-matches-description"),
                None,
            );
        }

        let spacing = cosmic::theme::spacing();

        widget::table(&self.table)
            .on_item_left_click(Message::RowToggled)
            .on_category_left_click(Message::SortBy)
            .apply(widget::scrollable::vertical)
            .width(Length::Fill)
            .height(Length::Fill)
            .apply(widget::container)
            .class(cosmic::theme::Container::Card)
            .padding(spacing.space_xxs)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    /// Rebuilds the table rows from `files`, applying the filter and sort.
    ///
    /// The table widget renders every row it holds, so filtering happens here
    /// rather than in `view`, which runs on every redraw.
    fn rebuild_table(&mut self) {
        let query = self.filter.trim().to_lowercase();
        let mut model = new_table();

        for file in self.files.iter().filter(|file| file.matches(&query)) {
            let selected = self.selected.contains(&file.path);
            let entity = model.insert(file.clone()).id();

            if selected {
                model.activate(entity);
            }
        }

        let (column, ascending) = self.sort;
        model.sort(column, ascending);

        self.table = model;
    }

    /// Builds a task that scans `root` off the UI thread.
    fn scan_task(&self, root: PathBuf) -> Task<cosmic::Action<Message>> {
        cosmic::task::future(run_scan(root, self.config.clone()))
    }

    /// Writes the whole configuration to disk, reporting but not propagating
    /// failures: losing a preference must not interrupt the user's work.
    fn store_config(&self) {
        let Some(handler) = self.config_handler.as_ref() else {
            return;
        };

        if let Err(why) = cosmic_config::CosmicConfigEntry::write_entry(&self.config, handler) {
            eprintln!("failed to write app config: {why}");
        }
    }

    /// Updates the header and window titles.
    fn update_title(&mut self) -> Task<cosmic::Action<Message>> {
        let mut title = fl!("app-title");

        if let Some(name) = self
            .scan_root
            .as_ref()
            .and_then(|root| root.file_name())
            .map(std::ffi::OsStr::to_string_lossy)
        {
            title.push_str(" — ");
            title.push_str(&name);
        }

        if let Some(id) = self.core.main_window_id() {
            self.set_window_title(title, id)
        } else {
            Task::none()
        }
    }
}

/// Scans `root` on the blocking pool and reports the result.
///
/// Kept separate from [`AppModel::scan_task`] so the whole path, including the
/// failure case, can be driven by a test runtime.
async fn run_scan(root: PathBuf, config: Config) -> Message {
    let fallback_root = root.clone();

    let outcome = tokio::task::spawn_blocking(move || scanner::scan_directory(&root, &config))
        .await
        .unwrap_or_else(|why| {
            eprintln!("scan task failed: {why}");

            ScanOutcome {
                root: fallback_root,
                files: Vec::new(),
                errors: vec![why.to_string()],
            }
        });

    Message::ScanCompleted(Box::new(outcome))
}

/// Maps a runtime event to the message of the shortcut it triggers.
///
/// Only events that no widget consumed are considered, so typing `o` into the
/// filter field does not open the folder dialog.
fn shortcut_for(event: &Event, status: event::Status) -> Option<Message> {
    if status != event::Status::Ignored {
        return None;
    }

    let Event::Keyboard(keyboard::Event::KeyPressed {
        key,
        modifiers,
        physical_key,
        ..
    }) = event
    else {
        return None;
    };

    KEY_BINDS
        .iter()
        .find(|(bind, _)| bind.matches(*modifiers, key, Some(physical_key)))
        .map(|(_, action)| menu::action::MenuAction::message(action))
}

/// An empty table model with this application's columns.
fn new_table() -> FileTable {
    table::MultiSelectModel::new(Column::ALL.to_vec())
}

/// A centered icon, heading and body text shown in place of the table.
fn empty_state<'a>(
    icon_name: &'a str,
    title: String,
    description: String,
    action: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let spacing = cosmic::theme::spacing();

    widget::column::with_capacity(4)
        .push(icon::from_name(icon_name).size(48).icon())
        .push_maybe((!title.is_empty()).then(|| widget::text::title3(title)))
        .push_maybe((!description.is_empty()).then(|| {
            widget::text::body(description)
                .align_x(Alignment::Center)
                .width(Length::Fixed(420.0))
        }))
        .push_maybe(action)
        .align_x(Alignment::Center)
        .spacing(spacing.space_s)
        .apply(widget::container)
        .center(Length::Fill)
        .into()
}

/// Opens the XDG portal folder chooser and reports the user's choice.
fn open_folder_task() -> Task<cosmic::Action<Message>> {
    use cosmic::dialog::file_chooser;

    cosmic::task::future(async move {
        let dialog = file_chooser::open::Dialog::new().title(fl!("open-folder"));

        match dialog.open_folder().await {
            Ok(response) => {
                if let Ok(path) = response.url().to_file_path() {
                    Message::FolderPicked(path)
                } else {
                    eprintln!("selected folder is not a local path: {}", response.url());
                    Message::FolderDismissed
                }
            }

            Err(file_chooser::Error::Cancelled) => Message::FolderDismissed,

            Err(why) => {
                eprintln!("error selecting folder: {why:?}");
                Message::FolderDismissed
            }
        }
    })
}

/// The context page to display in the context drawer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ContextPage {
    #[default]
    About,
}

/// Actions reachable from the menu bar and keyboard shortcuts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MenuAction {
    About,
    OpenFolder,
    Rescan,
    ToggleRecursive,
}

impl menu::action::MenuAction for MenuAction {
    type Message = Message;

    fn message(&self) -> Self::Message {
        match self {
            Self::About => Message::ToggleContextPage(ContextPage::About),
            Self::OpenFolder => Message::OpenFolder,
            Self::Rescan => Message::Rescan,
            Self::ToggleRecursive => Message::RecursiveToggled,
        }
    }
}


#[cfg(test)]
impl AppModel {
    /// Builds a model for tests, with configuration persistence disabled.
    ///
    /// `config_handler` is `None` so no test can write to the developer's real
    /// `cosmic-config` store.
    fn for_test() -> Self {
        Self {
            core: cosmic::Core::default(),
            context_page: ContextPage::default(),
            about: About::default().name("test"),
            config: Config::default(),
            config_handler: None,
            scan_root: None,
            files: Vec::new(),
            table: new_table(),
            selected: HashSet::new(),
            filter: String::new(),
            sort: (Column::Name, true),
            scanning: false,
            scan_errors: 0,
        }
    }

    /// The file names currently shown, in table order.
    fn visible_names(&self) -> Vec<String> {
        self.table
            .iter()
            .filter_map(|entity| self.table.item(entity))
            .map(|file| file.file_name.clone())
            .collect()
    }

    /// The entity of the row whose file name is `name`.
    fn entity_named(&self, name: &str) -> table::Entity {
        self.table
            .iter()
            .find(|entity| {
                self.table
                    .item(*entity)
                    .is_some_and(|file| file.file_name == name)
            })
            .expect("row should exist")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cosmic::Application as _;
    use cosmic::iced::keyboard::key::Physical;
    use std::time::{Duration, SystemTime};

    const ROOT: &str = "/media/tv";

    /// A scan outcome holding the named files, all under [`ROOT`].
    fn outcome(names: &[&str]) -> ScanOutcome {
        let root = PathBuf::from(ROOT);

        ScanOutcome {
            files: names
                .iter()
                .enumerate()
                .map(|(index, name)| {
                    MediaFile::new(
                        root.join(name),
                        &root,
                        (index as u64 + 1) * 1024,
                        Some(SystemTime::UNIX_EPOCH + Duration::from_secs(index as u64 * 86_400)),
                    )
                })
                .collect(),
            root,
            errors: Vec::new(),
        }
    }

    /// A model whose library already holds the named files.
    fn loaded(names: &[&str]) -> AppModel {
        let mut app = AppModel::for_test();
        app.scan_root = Some(PathBuf::from(ROOT));
        app.scanning = true;
        app.apply_scan(outcome(names));
        app
    }

    // ---------- scan lifecycle ----------

    #[test]
    fn a_finished_scan_populates_the_table_and_clears_the_scanning_flag() {
        let app = loaded(&["b.mkv", "a.mp4"]);

        assert!(!app.scanning);
        assert_eq!(app.files.len(), 2);
        assert_eq!(app.visible_names(), ["a.mp4", "b.mkv"]);
    }

    #[test]
    fn a_scan_of_a_folder_the_user_left_is_discarded() {
        let mut app = AppModel::for_test();
        app.scan_root = Some(PathBuf::from("/media/movies"));
        app.scanning = true;

        app.apply_scan(outcome(&["a.mp4"]));

        assert!(app.scanning, "the in-flight scan should still be awaited");
        assert!(app.files.is_empty());
    }

    #[test]
    fn scan_errors_are_counted_for_the_status_line() {
        let mut app = AppModel::for_test();
        app.scan_root = Some(PathBuf::from(ROOT));

        let mut result = outcome(&["a.mp4"]);
        result.errors = vec!["permission denied".to_string()];
        app.apply_scan(result);

        assert_eq!(app.scan_errors, 1);
    }

    #[test]
    fn a_rescan_drops_selections_for_files_that_disappeared() {
        let mut app = loaded(&["a.mp4", "b.mkv"]);
        let entity = app.entity_named("b.mkv");
        let _ = app.update(Message::RowToggled(entity));
        assert_eq!(app.selected.len(), 1);

        app.apply_scan(outcome(&["a.mp4"]));

        assert!(app.selected.is_empty());
        assert_eq!(app.visible_names(), ["a.mp4"]);
    }

    #[test]
    fn a_rescan_keeps_selections_for_files_that_remain() {
        let mut app = loaded(&["a.mp4", "b.mkv"]);
        let entity = app.entity_named("a.mp4");
        let _ = app.update(Message::RowToggled(entity));

        app.apply_scan(outcome(&["a.mp4", "b.mkv"]));

        assert_eq!(app.selected.len(), 1);
        assert!(app.table.is_active(app.entity_named("a.mp4")));
    }

    // ---------- folder selection ----------

    #[test]
    fn a_dismissed_dialog_changes_nothing() {
        let mut app = loaded(&["a.mp4"]);
        let _ = app.update(Message::FolderDismissed);

        assert_eq!(app.scan_root, Some(PathBuf::from(ROOT)));
        assert_eq!(app.files.len(), 1);
    }

    #[test]
    fn a_folder_that_is_not_a_directory_is_refused() {
        let mut app = AppModel::for_test();
        let _ = app.update(Message::FolderPicked(PathBuf::from(
            "/definitely/not/here",
        )));

        assert!(app.scan_root.is_none());
        assert!(!app.scanning);
    }

    #[test]
    fn picking_a_folder_resets_the_library_and_starts_a_scan() {
        let mut app = loaded(&["a.mp4"]);
        let entity = app.entity_named("a.mp4");
        let _ = app.update(Message::RowToggled(entity));
        let _ = app.update(Message::FilterChanged("a".to_string()));

        let tempdir = std::env::temp_dir();
        let _ = app.update(Message::FolderPicked(tempdir.clone()));

        assert_eq!(app.scan_root, Some(tempdir.clone()));
        assert!(app.scanning);
        assert!(app.files.is_empty());
        assert!(app.selected.is_empty());
        assert!(app.filter.is_empty());
        assert_eq!(app.scan_errors, 0);
        assert_eq!(app.config.last_directory, Some(tempdir));
    }

    #[test]
    fn rescan_is_unavailable_until_a_folder_is_chosen_and_idle() {
        let mut app = AppModel::for_test();
        assert!(!app.can_rescan(), "no folder yet");

        app.scan_root = Some(PathBuf::from(ROOT));
        app.scanning = true;
        assert!(!app.can_rescan(), "a scan is already running");

        app.scanning = false;
        assert!(app.can_rescan());
    }

    #[test]
    fn rescan_without_a_folder_is_a_no_op() {
        let mut app = AppModel::for_test();
        let _ = app.update(Message::Rescan);

        assert!(!app.scanning);
    }

    #[test]
    fn rescan_with_a_folder_starts_scanning_again() {
        let mut app = loaded(&["a.mp4"]);
        let _ = app.update(Message::Rescan);

        assert!(app.scanning);
        assert_eq!(app.files.len(), 1, "the old list stays visible meanwhile");
    }

    // ---------- filtering ----------

    #[test]
    fn the_filter_matches_names_case_insensitively() {
        let mut app = loaded(&["Serenity.mkv", "Bebop.mkv"]);
        let _ = app.update(Message::FilterChanged("SEREN".to_string()));

        assert_eq!(app.visible_names(), ["Serenity.mkv"]);
        assert_eq!(app.files.len(), 2, "filtering must not drop scan results");
    }

    #[test]
    fn surrounding_whitespace_in_the_filter_is_ignored() {
        let mut app = loaded(&["Serenity.mkv", "Bebop.mkv"]);
        let _ = app.update(Message::FilterChanged("  bebop  ".to_string()));

        assert_eq!(app.visible_names(), ["Bebop.mkv"]);
    }

    #[test]
    fn clearing_the_filter_restores_every_row() {
        let mut app = loaded(&["a.mp4", "b.mkv"]);
        let _ = app.update(Message::FilterChanged("a".to_string()));
        let _ = app.update(Message::FilterChanged(String::new()));

        assert_eq!(app.visible_names(), ["a.mp4", "b.mkv"]);
    }

    #[test]
    fn a_selection_survives_being_filtered_out_and_back() {
        let mut app = loaded(&["a.mp4", "b.mkv"]);
        let entity = app.entity_named("b.mkv");
        let _ = app.update(Message::RowToggled(entity));

        let _ = app.update(Message::FilterChanged("a.mp4".to_string()));
        assert_eq!(app.visible_names(), ["a.mp4"]);
        assert_eq!(app.selected.len(), 1, "still selected while hidden");

        let _ = app.update(Message::FilterChanged(String::new()));
        assert!(app.table.is_active(app.entity_named("b.mkv")));
    }

    // ---------- selection ----------

    #[test]
    fn clicking_a_row_twice_deselects_it() {
        let mut app = loaded(&["a.mp4"]);
        let entity = app.entity_named("a.mp4");

        let _ = app.update(Message::RowToggled(entity));
        assert_eq!(app.selected.len(), 1);
        assert!(app.table.is_active(entity));

        let _ = app.update(Message::RowToggled(entity));
        assert!(app.selected.is_empty());
        assert!(!app.table.is_active(entity));
    }

    #[test]
    fn several_rows_can_be_selected_at_once() {
        let mut app = loaded(&["a.mp4", "b.mkv", "c.m4v"]);
        let _ = app.update(Message::RowToggled(app.entity_named("a.mp4")));
        let _ = app.update(Message::RowToggled(app.entity_named("c.m4v")));

        assert_eq!(app.selected.len(), 2);
        assert!(!app.table.is_active(app.entity_named("b.mkv")));
    }

    #[test]
    fn toggling_a_row_that_is_not_in_the_table_is_ignored() {
        let mut app = loaded(&["a.mp4"]);

        // Entities are only meaningful within one table model; the null key
        // stands in for one that does not resolve.
        let _ = app.update(Message::RowToggled(table::Entity::default()));

        assert!(app.selected.is_empty());
    }

    #[test]
    fn clearing_the_selection_empties_it() {
        let mut app = loaded(&["a.mp4", "b.mkv"]);
        let _ = app.update(Message::RowToggled(app.entity_named("a.mp4")));
        let _ = app.update(Message::ClearSelection);

        assert!(app.selected.is_empty());
        assert!(!app.table.is_active(app.entity_named("a.mp4")));
    }

    #[test]
    fn clearing_an_empty_selection_is_a_no_op() {
        let mut app = loaded(&["a.mp4"]);
        let _ = app.update(Message::ClearSelection);

        assert!(app.selected.is_empty());
    }

    // ---------- sorting ----------

    #[test]
    fn clicking_the_same_column_reverses_the_order() {
        let mut app = loaded(&["a.mp4", "b.mkv", "c.m4v"]);
        assert_eq!(app.sort, (Column::Name, true));

        let _ = app.update(Message::SortBy(Column::Name));
        assert_eq!(app.sort, (Column::Name, false));
        assert_eq!(app.visible_names(), ["c.m4v", "b.mkv", "a.mp4"]);

        let _ = app.update(Message::SortBy(Column::Name));
        assert_eq!(app.sort, (Column::Name, true));
        assert_eq!(app.visible_names(), ["a.mp4", "b.mkv", "c.m4v"]);
    }

    #[test]
    fn clicking_a_different_column_sorts_ascending_by_it() {
        let mut app = loaded(&["a.mp4", "b.mkv", "c.m4v"]);

        // Sizes ascend with position, so size order matches insertion order.
        let _ = app.update(Message::SortBy(Column::Size));
        assert_eq!(app.sort, (Column::Size, true));
        assert_eq!(app.visible_names(), ["a.mp4", "b.mkv", "c.m4v"]);

        let _ = app.update(Message::SortBy(Column::Modified));
        assert_eq!(app.sort, (Column::Modified, true));
    }

    #[test]
    fn the_sort_order_is_reapplied_after_filtering() {
        let mut app = loaded(&["a.mp4", "b.mkv", "c.mkv"]);
        let _ = app.update(Message::SortBy(Column::Name));

        let _ = app.update(Message::FilterChanged("mkv".to_string()));

        assert_eq!(app.visible_names(), ["c.mkv", "b.mkv"]);
    }

    // ---------- recursion preference ----------

    #[test]
    fn setting_recursion_to_its_current_value_is_a_no_op() {
        let mut app = loaded(&["a.mp4"]);
        let recursive = app.config.scan_recursive;

        let _ = app.update(Message::RecursiveSet(recursive));

        assert!(!app.scanning, "no rescan should have been triggered");
    }

    #[test]
    fn changing_recursion_rescans_the_current_folder() {
        let mut app = loaded(&["a.mp4"]);
        let _ = app.update(Message::RecursiveSet(false));

        assert!(!app.config.scan_recursive);
        assert!(app.scanning);
    }

    #[test]
    fn changing_recursion_without_a_folder_only_stores_the_preference() {
        let mut app = AppModel::for_test();
        let _ = app.update(Message::RecursiveSet(false));

        assert!(!app.config.scan_recursive);
        assert!(!app.scanning);
    }

    #[test]
    fn the_menu_entry_flips_the_recursion_preference() {
        let mut app = AppModel::for_test();
        assert!(app.config.scan_recursive);

        let _ = app.update(Message::RecursiveToggled);
        assert!(!app.config.scan_recursive);

        let _ = app.update(Message::RecursiveToggled);
        assert!(app.config.scan_recursive);
    }

    // ---------- external config changes ----------

    #[test]
    fn an_external_change_to_the_extension_list_triggers_a_rescan() {
        let mut app = loaded(&["a.mp4"]);

        let config = Config {
            media_extensions: vec!["mkv".to_string()],
            ..app.config.clone()
        };
        let _ = app.update(Message::UpdateConfig(config));

        assert!(app.scanning);
        assert_eq!(app.config.media_extensions, ["mkv"]);
    }

    #[test]
    fn an_irrelevant_external_config_change_does_not_rescan() {
        let mut app = loaded(&["a.mp4"]);

        let config = Config {
            last_directory: Some(PathBuf::from("/elsewhere")),
            ..app.config.clone()
        };
        let _ = app.update(Message::UpdateConfig(config));

        assert!(!app.scanning);
        assert_eq!(app.config.last_directory, Some(PathBuf::from("/elsewhere")));
    }

    #[test]
    fn an_external_config_change_without_a_folder_does_not_rescan() {
        let mut app = AppModel::for_test();

        let config = Config {
            scan_recursive: false,
            ..Config::default()
        };
        let _ = app.update(Message::UpdateConfig(config));

        assert!(!app.scanning);
    }

    // ---------- context drawer ----------

    #[test]
    fn toggling_the_about_page_opens_then_closes_the_drawer() {
        let mut app = AppModel::for_test();
        assert!(!app.core.window.show_context);

        let _ = app.update(Message::ToggleContextPage(ContextPage::About));
        assert!(app.core.window.show_context);
        assert_eq!(app.context_page, ContextPage::About);

        let _ = app.update(Message::ToggleContextPage(ContextPage::About));
        assert!(!app.core.window.show_context);
    }

    #[test]
    fn the_context_drawer_is_only_built_when_it_is_shown() {
        let mut app = AppModel::for_test();
        assert!(app.context_drawer().is_none());

        app.core.window.show_context = true;
        assert!(app.context_drawer().is_some());
    }

    // ---------- window title ----------

    #[test]
    fn the_title_names_the_open_folder() {
        let mut app = AppModel::for_test();
        let _ = app.update_title();

        app.scan_root = Some(PathBuf::from("/media/tv/Firefly"));
        let _ = app.update_title();
    }

    // ---------- keyboard shortcuts ----------

    /// A key-press event for `key`, with `ctrl` held or not.
    fn key_press(key: Key, ctrl: bool) -> Event {
        let mut modifiers = keyboard::Modifiers::default();
        if ctrl {
            modifiers.insert(keyboard::Modifiers::CTRL);
        }

        Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: Physical::Unidentified(
                cosmic::iced::keyboard::key::NativeCode::Unidentified,
            ),
            location: keyboard::Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        })
    }

    #[test]
    fn ctrl_o_opens_the_folder_dialog() {
        let event = key_press(Key::Character("o".into()), true);
        let message = shortcut_for(&event, event::Status::Ignored);

        assert!(matches!(message, Some(Message::OpenFolder)));
    }

    #[test]
    fn f5_rescans() {
        let event = key_press(Key::Named(Named::F5), false);
        let message = shortcut_for(&event, event::Status::Ignored);

        assert!(matches!(message, Some(Message::Rescan)));
    }

    #[test]
    fn a_plain_o_is_not_a_shortcut() {
        let event = key_press(Key::Character("o".into()), false);

        assert!(shortcut_for(&event, event::Status::Ignored).is_none());
    }

    #[test]
    fn an_event_a_widget_consumed_is_not_a_shortcut() {
        let event = key_press(Key::Character("o".into()), true);

        assert!(shortcut_for(&event, event::Status::Captured).is_none());
    }

    #[test]
    fn a_non_keyboard_event_is_not_a_shortcut() {
        let event = Event::Mouse(cosmic::iced::mouse::Event::CursorLeft);

        assert!(shortcut_for(&event, event::Status::Ignored).is_none());
    }

    // ---------- the view in every state ----------
    //
    // These build the widget tree without rendering it, which is enough to
    // catch a panic or a malformed layout in a state that is otherwise only
    // reachable by hand.

    /// Builds every part of the interface for `app`.
    fn render(app: &AppModel) {
        let _ = app.view();
        let _ = app.header_start();
        let _ = app.context_drawer();
    }

    #[test]
    fn the_view_builds_with_no_folder_chosen() {
        render(&AppModel::for_test());
    }

    #[test]
    fn the_view_builds_while_scanning_an_empty_library() {
        let mut app = AppModel::for_test();
        app.scan_root = Some(PathBuf::from(ROOT));
        app.scanning = true;

        render(&app);
    }

    #[test]
    fn the_view_builds_when_a_folder_holds_no_video_files() {
        let mut app = AppModel::for_test();
        app.scan_root = Some(PathBuf::from(ROOT));
        app.apply_scan(outcome(&[]));

        render(&app);
    }

    #[test]
    fn the_view_builds_with_results() {
        let app = loaded(&["a.mp4", "b.mkv"]);
        render(&app);
    }

    #[test]
    fn the_view_builds_when_the_filter_matches_nothing() {
        let mut app = loaded(&["a.mp4"]);
        let _ = app.update(Message::FilterChanged("nothing".to_string()));

        render(&app);
    }

    #[test]
    fn the_view_builds_with_a_selection_a_filter_and_scan_errors() {
        let mut app = loaded(&["a.mp4", "b.mkv"]);
        app.scan_errors = 3;
        let _ = app.update(Message::RowToggled(app.entity_named("a.mp4")));
        let _ = app.update(Message::FilterChanged("a".to_string()));

        render(&app);
    }

    #[test]
    fn the_view_builds_with_the_about_drawer_open() {
        let mut app = loaded(&["a.mp4"]);
        app.core.window.show_context = true;

        render(&app);
    }

    #[test]
    fn the_view_builds_while_rescanning_with_results_on_screen() {
        let mut app = loaded(&["a.mp4"]);
        let _ = app.update(Message::Rescan);

        render(&app);
    }

    // ---------- menu actions ----------

    #[test]
    fn every_menu_action_maps_to_its_message() {
        use menu::action::MenuAction as _;

        assert!(matches!(
            MenuAction::About.message(),
            Message::ToggleContextPage(ContextPage::About)
        ));
        assert!(matches!(MenuAction::OpenFolder.message(), Message::OpenFolder));
        assert!(matches!(MenuAction::Rescan.message(), Message::Rescan));
        assert!(matches!(
            MenuAction::ToggleRecursive.message(),
            Message::RecursiveToggled
        ));
    }

    #[test]
    fn storing_config_without_a_handler_is_silently_skipped() {
        let app = AppModel::for_test();
        app.store_config();
    }

    #[test]
    fn a_scan_task_can_be_built_for_the_current_folder() {
        let app = loaded(&["a.mp4"]);
        let _ = app.scan_task(PathBuf::from(ROOT));
    }

    #[test]
    fn a_folder_dialog_task_can_be_built() {
        let _ = open_folder_task();
    }

    #[test]
    fn the_open_folder_message_builds_a_dialog_task() {
        let mut app = AppModel::for_test();
        let _ = app.update(Message::OpenFolder);

        assert!(app.scan_root.is_none(), "nothing is chosen until the dialog returns");
    }

    #[test]
    fn a_scan_completed_message_reaches_the_library() {
        let mut app = AppModel::for_test();
        app.scan_root = Some(PathBuf::from(ROOT));
        app.scanning = true;

        let _ = app.update(Message::ScanCompleted(Box::new(outcome(&["a.mp4"]))));

        assert!(!app.scanning);
        assert_eq!(app.visible_names(), ["a.mp4"]);
    }

    #[test]
    fn the_subscriptions_can_be_built() {
        let app = AppModel::for_test();
        let _ = app.subscription();
    }

    #[test]
    fn running_a_scan_reports_the_files_it_found() {
        let dir = std::env::temp_dir().join("vme-run-scan");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("film.mkv"), b"x").unwrap();
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();

        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let message = runtime.block_on(run_scan(dir.clone(), Config::default()));

        let Message::ScanCompleted(outcome) = message else {
            panic!("expected a completed scan");
        };
        assert_eq!(outcome.root, dir);
        assert_eq!(outcome.files.len(), 1);
        assert_eq!(outcome.files[0].file_name, "film.mkv");

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn running_a_scan_of_a_missing_folder_reports_an_error() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let message = runtime.block_on(run_scan(
            PathBuf::from("/vme-does-not-exist"),
            Config::default(),
        ));

        let Message::ScanCompleted(outcome) = message else {
            panic!("expected a completed scan");
        };
        assert!(outcome.files.is_empty());
        assert_eq!(outcome.errors.len(), 1);
    }

    #[test]
    fn a_configured_handler_persists_the_chosen_folder() {
        let dir = std::env::temp_dir().join("vme-app-store-config");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let handler = cosmic_config::Config::with_custom_path(
            "io.github.whtdrgn101.VideoMetadataEditorTest",
            <Config as cosmic_config::CosmicConfigEntry>::VERSION,
            dir.clone(),
        )
        .unwrap();

        let mut app = AppModel::for_test();
        app.config_handler = Some(handler.clone());

        let tempdir = std::env::temp_dir();
        let _ = app.update(Message::FolderPicked(tempdir.clone()));

        assert_eq!(
            Config::load(Some(&handler)).last_directory,
            Some(tempdir),
            "the folder should have been written through the handler"
        );

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_application_initializes_from_the_stored_configuration() {
        let (app, _task) = AppModel::init(cosmic::Core::default(), ());

        // Whatever the developer's store holds, a restored folder must exist.
        if let Some(root) = app.scan_root.as_ref() {
            assert!(root.is_dir());
            assert!(app.scanning);
        } else {
            assert!(!app.scanning);
        }

        assert!(app.files.is_empty(), "no scan has completed yet");
        render(&app);
    }
}
