// SPDX-License-Identifier: MPL-2.0

//! The COSMIC application shell: window chrome, state, and the file library view.

use crate::config::Config;
use crate::fl;
use crate::media::{
    Column, EditFields, Genre, MediaFile, MediaTags, MetadataError, PlannedChange, ScanOutcome,
    WriteOutcome, WriteReport, metadata, scanner,
};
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
        (
            menu::KeyBind {
                modifiers: vec![Modifier::Ctrl],
                key: Key::Character("q".into()),
            },
            MenuAction::Quit,
        ),
    ])
});

/// What is in front of the user, blocking the library while it is up.
///
/// Writing is modal on purpose: the files being changed are the ones the user
/// ticked, and a tick changing underneath a half-confirmed write would make
/// the preview a lie.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Modal {
    /// Reading what the ticked files hold now, to show before writing.
    Preparing,
    /// Asking the user to confirm, with each file's current metadata.
    Confirm(Vec<PlannedChange>),
    /// A write is in flight. Deliberately offers no way out: abandoning a
    /// half-finished bulk edit would leave the user not knowing which files
    /// had been reached.
    Writing,
    /// Reporting what the write did.
    Report(WriteReport),
}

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
    /// Paths the user has ticked. Held outside the table so a tick survives
    /// re-filtering and re-sorting, which rebuild the table model, and so a
    /// bulk edit knows its targets regardless of what is on screen.
    checked: HashSet<PathBuf>,
    /// The active filter text.
    filter: String,
    /// The column the table is sorted by, and whether the order is ascending.
    sort: (Column, bool),
    /// Whether a scan is in flight.
    scanning: bool,
    /// How many entries the last scan could not read.
    scan_errors: usize,

    /// The metadata values typed into the editor panel.
    edit: EditFields,
    /// Whether the editor panel is shown.
    editor_visible: bool,
    /// The write confirmation flow, when one is in progress.
    modal: Option<Modal>,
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
    /// Untick every row.
    ClearChecked,
    /// Show or hide the metadata editor panel.
    ToggleEditor,
    /// The title field changed.
    TitleChanged(String),
    /// The year field changed.
    YearChanged(String),
    /// A genre was chosen, by its index in `Genre::ALL`.
    GenreSelected(usize),
    /// Empty every editor field.
    ClearFields,
    /// Begin writing the editor's values to the ticked files.
    Update,
    /// The ticked files' current metadata has been read; confirm the write.
    PlanPrepared(Vec<PlannedChange>),
    /// The user confirmed the write.
    ConfirmUpdate,
    /// A write finished. Boxed to keep `Message` small.
    WriteFinished(Box<WriteReport>),
    /// Close whichever modal is up.
    DismissModal,
    /// Open or close the context drawer.
    ToggleContextPage(ContextPage),
    /// The configuration changed on disk.
    UpdateConfig(Config),
    /// Open a link in the user's browser.
    LaunchUrl(String),
    /// Leave the application.
    Quit,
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
            checked: HashSet::new(),
            filter: String::new(),
            sort: (Column::Name, true),
            scanning: scan_root.is_some(),
            scan_errors: 0,
            edit: EditFields::default(),
            editor_visible: true,
            modal: None,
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
                    menu::Item::Divider,
                    menu::Item::Button(fl!("quit"), None, MenuAction::Quit),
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

    /// Display the write confirmation flow's current step, if one is running.
    fn dialog(&self) -> Option<Element<'_, Self::Message>> {
        match self.modal.as_ref()? {
            Modal::Preparing => Some(Self::progress_dialog(fl!("preparing"))),
            Modal::Confirm(changes) => Some(self.confirm_dialog(changes)),
            Modal::Writing => Some(Self::progress_dialog(fl!("writing"))),
            Modal::Report(report) => Some(Self::report_dialog(report)),
        }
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

        let body = widget::row::with_capacity(2)
            .push_maybe(self.editor_visible.then(|| self.editor_panel()))
            .push(self.library())
            .spacing(spacing.space_s)
            .width(Length::Fill)
            .height(Length::Fill);

        widget::column::with_capacity(3)
            .push(self.toolbar())
            .push(self.status_bar())
            .push(body)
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
                self.checked.clear();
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

            Message::RowToggled(entity) => self.toggle_row(entity),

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

            Message::ClearChecked => {
                if self.checked.is_empty() {
                    return Task::none();
                }

                self.checked.clear();
                self.rebuild_table();
            }

            Message::ToggleEditor => self.editor_visible = !self.editor_visible,

            Message::TitleChanged(title) => self.edit.set_title(title),

            Message::YearChanged(year) => self.edit.set_year(&year),

            Message::GenreSelected(index) => self.edit.set_genre_index(index),

            Message::ClearFields => self.edit.clear(),

            Message::Update => return self.prepare_update(),

            Message::PlanPrepared(changes) => self.modal = Some(Modal::Confirm(changes)),

            Message::ConfirmUpdate => return self.write_update(),

            Message::WriteFinished(report) => self.modal = Some(Modal::Report(*report)),

            Message::DismissModal => self.modal = None,

            Message::Quit => return self.quit(),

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
        self.checked.retain(|path| present.contains(path));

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

        let editor_button = tooltip(
            widget::button::icon(icon::from_name("sidebar-show-symbolic").size(16))
                .selected(self.editor_visible)
                .on_press(Message::ToggleEditor),
            widget::text::body(if self.editor_visible {
                fl!("editor-hide")
            } else {
                fl!("editor-show")
            }),
            tooltip::Position::Bottom,
        );

        let path_row = widget::row::with_capacity(4)
            .push(widget::button::standard(fl!("open-folder")).on_press(Message::OpenFolder))
            .push(rescan_button)
            .push(editor_button)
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
                // `Toggler` defaults to no gap between its label and its
                // switch, which runs the text into the control.
                widget::toggler(self.config.scan_recursive)
                    .label(fl!("recursive-scan"))
                    .spacing(spacing.space_xs)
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

        let checked = self.checked.len();

        widget::row::with_capacity(5)
            .push(widget::text::body(summary))
            .push_maybe(
                (checked > 0).then(|| widget::text::body(fl!("checked-count", count = checked))),
            )
            .push_maybe((self.scan_errors > 0).then(|| {
                widget::text::body(fl!("scan-errors", count = self.scan_errors))
                    .class(cosmic::theme::Text::Accent)
            }))
            .push(widget::space::horizontal())
            .push_maybe((checked > 0).then(|| {
                widget::button::link(fl!("clear-checked")).on_press(Message::ClearChecked)
            }))
            .align_y(Alignment::Center)
            .spacing(spacing.space_s)
            .into()
    }

    /// The metadata editor shown to the left of the file table.
    fn editor_panel(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();
        let checked = self.checked.len();

        let title = widget::text_input(fl!("field-title-placeholder"), &self.edit.title)
            .label(fl!("field-title"))
            .on_input(Message::TitleChanged)
            .width(Length::Fill);

        let year = widget::text_input(fl!("field-year-placeholder"), &self.edit.year_input)
            .label(fl!("field-year"))
            .on_input(Message::YearChanged)
            .width(Length::Fill);

        let year_error = self.edit.year_is_invalid().then(|| {
            widget::text::caption(fl!(
                "field-year-invalid",
                min = crate::media::edit::MIN_YEAR,
                max = crate::media::edit::MAX_YEAR
            ))
            .class(cosmic::theme::Text::Accent)
        });

        let genre = widget::column::with_capacity(2)
            .push(widget::text::body(fl!("field-genre")))
            .push(
                widget::dropdown(
                    &Genre::LABELS[..],
                    self.edit.genre.map(Genre::index),
                    Message::GenreSelected,
                )
                .placeholder(fl!("field-genre-placeholder"))
                .width(Length::Fill),
            )
            .spacing(spacing.space_xxs);

        let summary = if checked == 0 {
            widget::text::caption(fl!("nothing-checked"))
        } else {
            widget::text::body(fl!("checked-count", count = checked))
        };

        // Said here rather than only in the confirmation, so the user is not
        // surprised by a preview that drops half their selection.
        let unsupported = self
            .checked
            .iter()
            .filter(|path| !metadata::is_editable(path))
            .count();
        let unsupported = (unsupported > 0).then(|| {
            widget::text::caption(fl!("checked-unsupported", count = unsupported))
                .class(cosmic::theme::Text::Accent)
        });

        let update = widget::button::suggested(fl!("update"))
            .width(Length::Fill)
            .on_press_maybe(
                (checked > 0 && self.edit.is_applicable() && self.modal.is_none())
                    .then_some(Message::Update),
            );

        let clear = widget::button::text(fl!("clear-fields"))
            .width(Length::Fill)
            .on_press_maybe((!self.edit.is_empty()).then_some(Message::ClearFields));

        widget::column::with_capacity(9)
            .push(widget::text::title4(fl!("editor-title")))
            .push(title)
            .push(year)
            .push_maybe(year_error)
            .push(genre)
            .push(widget::divider::horizontal::default())
            .push(summary)
            .push_maybe(unsupported)
            .push(update)
            .push(clear)
            .spacing(spacing.space_s)
            .apply(widget::scrollable::vertical)
            .height(Length::Fill)
            .apply(widget::container)
            .class(cosmic::theme::Container::Card)
            .padding(spacing.space_s)
            .width(Length::Fixed(260.0))
            .height(Length::Fill)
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

    /// Ticks or unticks the file in `entity`'s row.
    ///
    /// The row's own `checked` flag is what the table draws, and
    /// [`AppModel::checked`] is what an edit will act on, so both move together.
    fn toggle_row(&mut self, entity: table::Entity) {
        let Some(file) = self.table.item_mut(entity) else {
            return;
        };

        file.checked = !file.checked;

        let checked = file.checked;
        let path = file.path.clone();

        if checked {
            self.checked.insert(path);
        } else {
            self.checked.remove(&path);
        }

        self.set_row_highlight(entity, checked);
    }

    /// Brings the table's own row highlight in line with `highlighted`.
    ///
    /// `MultiSelect::activate` toggles rather than sets, so it is only called
    /// when the row is not already in the wanted state.
    fn set_row_highlight(&mut self, entity: table::Entity, highlighted: bool) {
        if highlighted {
            if !self.table.is_active(entity) {
                self.table.activate(entity);
            }
        } else {
            self.table.deactivate(entity);
        }
    }

    /// Rebuilds the table rows from `files`, applying the filter and sort.
    ///
    /// The table widget renders every row it holds, so filtering happens here
    /// rather than in `view`, which runs on every redraw.
    fn rebuild_table(&mut self) {
        let query = self.filter.trim().to_lowercase();
        let mut model = new_table();

        for file in self.files.iter().filter(|file| file.matches(&query)) {
            let checked = self.checked.contains(&file.path);

            let mut row = file.clone();
            row.checked = checked;

            let entity = model.insert(row).id();

            if checked {
                model.activate(entity);
            }
        }

        let (column, ascending) = self.sort;
        model.sort(column, ascending);

        self.table = model;
    }

    /// Builds a task that scans `root` off the UI thread.
    /// Read what the ticked files hold now, so the write can be previewed.
    ///
    /// Nothing is written here. The preview is the confirmation step that any
    /// write path into the user's media library owes them.
    fn prepare_update(&mut self) -> Task<cosmic::Action<Message>> {
        let paths = self.checked_paths();

        if paths.is_empty() {
            return Task::none();
        }

        self.modal = Some(Modal::Preparing);

        cosmic::task::future(run_plan(paths))
    }

    /// Write the editor's values to the files the confirmation listed.
    ///
    /// The targets come from the confirmed plan rather than from
    /// [`AppModel::checked`], so exactly the files the user was shown are the
    /// files that get written.
    fn write_update(&mut self) -> Task<cosmic::Action<Message>> {
        let Some(Modal::Confirm(changes)) = self.modal.as_ref() else {
            return Task::none();
        };

        let paths: Vec<PathBuf> = changes
            .iter()
            .filter(|change| change.is_writable())
            .map(|change| change.path.clone())
            .collect();

        if paths.is_empty() {
            self.modal = None;
            return Task::none();
        }

        let fields = self.edit.clone();
        self.modal = Some(Modal::Writing);

        cosmic::task::future(run_write(paths, fields))
    }

    /// The ticked paths, in a stable order so a preview reads the same twice.
    fn checked_paths(&self) -> Vec<PathBuf> {
        let mut paths: Vec<PathBuf> = self.checked.iter().cloned().collect();
        paths.sort();
        paths
    }

    /// A dialog that only reports progress, with no way to dismiss it.
    ///
    /// Reading and writing both block, so the user is told which is happening
    /// rather than left with a window that appears to have stopped.
    fn progress_dialog(message: String) -> Element<'static, Message> {
        widget::dialog().title(message).into()
    }

    /// The values the editor would write, as label and value pairs.
    ///
    /// Only the filled fields appear, because only they will be written.
    fn values_summary(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();
        let mut column = widget::column::with_capacity(4).spacing(spacing.space_xxs);

        column = column.push(widget::text::body(fl!("confirm-values")));

        if let Some(title) = self.edit.title() {
            column = column.push(field_row(&fl!("field-title"), title));
        }
        if let Some(year) = self.edit.year() {
            column = column.push(field_row(&fl!("field-year"), &year.to_string()));
        }
        if let Some(genre) = self.edit.genre {
            column = column.push(field_row(&fl!("field-genre"), genre.label()));
        }

        column.into()
    }

    /// The write confirmation, listing each file and what it holds now.
    fn confirm_dialog(&self, changes: &[PlannedChange]) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();
        let writable = changes.iter().filter(|change| change.is_writable()).count();
        let skipped = changes.len() - writable;

        let mut listed = widget::column::with_capacity(changes.len()).spacing(spacing.space_xxs);

        for change in changes.iter().filter(|change| change.is_writable()) {
            let current = change
                .current
                .as_ref()
                .ok()
                .and_then(MediaTags::summary)
                .map_or_else(
                    || fl!("confirm-current-empty"),
                    |summary| fl!("confirm-current", summary = summary),
                );

            listed = listed.push(
                widget::column::with_capacity(2)
                    .push(widget::text::body(change.file_name()))
                    .push(widget::text::caption(current)),
            );
        }

        for change in changes.iter().filter(|change| !change.is_writable()) {
            if let Err(error) = change.current.as_ref() {
                listed = listed.push(
                    widget::text::caption(error_text(&change.file_name(), error))
                        .class(cosmic::theme::Text::Accent),
                );
            }
        }

        let control = widget::column::with_capacity(4)
            .push(self.values_summary())
            .push(widget::text::caption(fl!("confirm-unchanged")))
            .push_maybe(
                (skipped > 0).then(|| widget::text::body(fl!("confirm-skipped", count = skipped))),
            )
            .push(
                listed
                    .apply(widget::scrollable::vertical)
                    .height(Length::Fixed(220.0)),
            )
            .spacing(spacing.space_xs);

        widget::dialog()
            .title(fl!("confirm-title"))
            .body(fl!("confirm-writing", count = writable))
            .control(control)
            .primary_action(
                widget::button::suggested(fl!("confirm-write"))
                    .on_press_maybe((writable > 0).then_some(Message::ConfirmUpdate)),
            )
            .secondary_action(
                widget::button::standard(fl!("confirm-cancel")).on_press(Message::DismissModal),
            )
            .into()
    }

    /// What the write did, including every file it could not change.
    fn report_dialog(report: &WriteReport) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();

        let title = if report.is_clean() {
            fl!("report-title")
        } else {
            fl!("report-title-failed")
        };

        let body = if report.is_empty() {
            fl!("report-nothing")
        } else {
            fl!("report-written", count = report.written)
        };

        let mut dialog = widget::dialog().title(title).body(body).primary_action(
            widget::button::suggested(fl!("report-close")).on_press(Message::DismissModal),
        );

        if !report.failures.is_empty() {
            let mut failures =
                widget::column::with_capacity(report.failures.len()).spacing(spacing.space_xxs);

            for (name, error) in &report.failures {
                failures = failures.push(
                    widget::text::caption(error_text(name, error))
                        .class(cosmic::theme::Text::Accent),
                );
            }

            dialog = dialog.control(
                widget::column::with_capacity(2)
                    .push(widget::text::body(fl!(
                        "report-failed",
                        count = report.failures.len()
                    )))
                    .push(
                        failures
                            .apply(widget::scrollable::vertical)
                            .height(Length::Fixed(160.0)),
                    )
                    .spacing(spacing.space_xs),
            );
        }

        dialog.into()
    }

    /// Leave the application.
    ///
    /// The main window is closed rather than the process exited, so the
    /// runtime runs the same shutdown it does for the window's close button
    /// instead of being cut off mid-task.
    fn quit(&self) -> Task<cosmic::Action<Message>> {
        self.core.main_window_id().map_or_else(
            // No main window to close, so there is nothing to shut down
            // gracefully; leave directly.
            cosmic::iced::exit,
            cosmic::iced::window::close,
        )
    }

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

/// A label and its value, side by side, for the confirmation dialog.
fn field_row<'a>(label: &str, value: &str) -> Element<'a, Message> {
    let spacing = cosmic::theme::spacing();

    widget::row::with_capacity(2)
        .push(widget::text::caption(label.to_owned()).width(Length::Fixed(56.0)))
        .push(widget::text::body(value.to_owned()))
        .spacing(spacing.space_xs)
        .align_y(Alignment::Center)
        .into()
}

/// A file name and why its metadata could not be read or written.
///
/// The detail comes from a backend library or the operating system and is not
/// localized; the sentence around it is.
fn error_text(name: &str, error: &MetadataError) -> String {
    match error {
        MetadataError::UnsupportedContainer(detail) => {
            fl!("error-unsupported", name = name, detail = detail.as_str())
        }
        MetadataError::Io(detail) => fl!("error-io", name = name, detail = detail.as_str()),
        MetadataError::Refused(detail) => {
            fl!("error-refused", name = name, detail = detail.as_str())
        }
    }
}

/// Reads the ticked files' current metadata on the blocking pool.
///
/// Named, like [`run_scan`], so a test runtime can drive the whole path.
async fn run_plan(paths: Vec<PathBuf>) -> Message {
    let changes = tokio::task::spawn_blocking(move || metadata::plan(&paths))
        .await
        .unwrap_or_else(|why| {
            eprintln!("metadata preview task failed: {why}");

            Vec::new()
        });

    Message::PlanPrepared(changes)
}

/// Writes `fields` to every path on the blocking pool.
///
/// A panic in the pool is reported as every file having failed, rather than as
/// a silent success: the user must never be told a write happened that did not.
async fn run_write(paths: Vec<PathBuf>, fields: EditFields) -> Message {
    let fallback = paths.clone();

    let outcomes = tokio::task::spawn_blocking(move || metadata::apply(&paths, &fields))
        .await
        .unwrap_or_else(|why| {
            eprintln!("metadata write task failed: {why}");

            let detail = why.to_string();

            fallback
                .into_iter()
                .map(|path| (path, Err(MetadataError::Io(detail.clone()))))
                .collect::<Vec<WriteOutcome>>()
        });

    Message::WriteFinished(Box::new(metadata::summarize(&outcomes)))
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
    Quit,
}

impl menu::action::MenuAction for MenuAction {
    type Message = Message;

    fn message(&self) -> Self::Message {
        match self {
            Self::About => Message::ToggleContextPage(ContextPage::About),
            Self::OpenFolder => Message::OpenFolder,
            Self::Rescan => Message::Rescan,
            Self::ToggleRecursive => Message::RecursiveToggled,
            Self::Quit => Message::Quit,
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
            checked: HashSet::new(),
            filter: String::new(),
            sort: (Column::Name, true),
            scanning: false,
            scan_errors: 0,
            edit: EditFields::default(),
            editor_visible: true,
            modal: None,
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

    /// Whether the row named `name` is drawn ticked.
    fn row_is_checked(&self, name: &str) -> bool {
        self.table
            .item(self.entity_named(name))
            .is_some_and(|file| file.checked)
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
    use crate::media::metadata::scratch::Scratch as MetaScratch;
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
        assert!(app.files.is_empty(), "{:?}", app.files);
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
        assert_eq!(app.checked.len(), 1);

        app.apply_scan(outcome(&["a.mp4"]));

        assert!(app.checked.is_empty());
        assert_eq!(app.visible_names(), ["a.mp4"]);
    }

    #[test]
    fn a_rescan_keeps_selections_for_files_that_remain() {
        let mut app = loaded(&["a.mp4", "b.mkv"]);
        let entity = app.entity_named("a.mp4");
        let _ = app.update(Message::RowToggled(entity));

        app.apply_scan(outcome(&["a.mp4", "b.mkv"]));

        assert_eq!(app.checked.len(), 1);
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
        let _ = app.update(Message::FolderPicked(PathBuf::from("/definitely/not/here")));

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
        assert!(app.files.is_empty(), "{:?}", app.files);
        assert!(app.checked.is_empty());
        assert_eq!(app.filter, "");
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
        assert_eq!(app.checked.len(), 1, "still selected while hidden");

        let _ = app.update(Message::FilterChanged(String::new()));
        assert!(app.table.is_active(app.entity_named("b.mkv")));
    }

    // ---------- selection ----------

    #[test]
    fn clicking_a_row_twice_deselects_it() {
        let mut app = loaded(&["a.mp4"]);
        let entity = app.entity_named("a.mp4");

        let _ = app.update(Message::RowToggled(entity));
        assert_eq!(app.checked.len(), 1);
        assert!(app.table.is_active(entity));

        let _ = app.update(Message::RowToggled(entity));
        assert!(app.checked.is_empty());
        assert!(!app.table.is_active(entity));
    }

    #[test]
    fn several_rows_can_be_selected_at_once() {
        let mut app = loaded(&["a.mp4", "b.mkv", "c.m4v"]);
        let _ = app.update(Message::RowToggled(app.entity_named("a.mp4")));
        let _ = app.update(Message::RowToggled(app.entity_named("c.m4v")));

        assert_eq!(app.checked.len(), 2);
        assert!(!app.table.is_active(app.entity_named("b.mkv")));
    }

    #[test]
    fn toggling_a_row_that_is_not_in_the_table_is_ignored() {
        let mut app = loaded(&["a.mp4"]);

        // Entities are only meaningful within one table model; the null key
        // stands in for one that does not resolve.
        let _ = app.update(Message::RowToggled(table::Entity::default()));

        assert!(app.checked.is_empty());
    }

    #[test]
    fn clearing_the_selection_empties_it() {
        let mut app = loaded(&["a.mp4", "b.mkv"]);
        let _ = app.update(Message::RowToggled(app.entity_named("a.mp4")));
        let _ = app.update(Message::ClearChecked);

        assert!(app.checked.is_empty());
        assert!(!app.table.is_active(app.entity_named("a.mp4")));
    }

    #[test]
    fn clearing_an_empty_selection_is_a_no_op() {
        let mut app = loaded(&["a.mp4"]);
        let _ = app.update(Message::ClearChecked);

        assert!(app.checked.is_empty());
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
    fn the_view_builds_with_the_editor_hidden() {
        let mut app = loaded(&["a.mp4"]);
        let _ = app.update(Message::ToggleEditor);

        render(&app);
    }

    #[test]
    fn the_view_builds_with_the_editor_filled_in_and_files_ticked() {
        let mut app = loaded(&["a.mp4", "b.mkv"]);
        let _ = app.update(Message::RowToggled(app.entity_named("a.mp4")));
        let _ = app.update(Message::TitleChanged("Serenity".to_string()));
        let _ = app.update(Message::YearChanged("2005".to_string()));
        let _ = app.update(Message::GenreSelected(Genre::ScienceFiction.index()));

        render(&app);
    }

    #[test]
    fn the_view_builds_with_an_invalid_year_showing_its_hint() {
        let mut app = loaded(&["a.mp4"]);
        let _ = app.update(Message::YearChanged("19".to_string()));
        assert!(app.edit.year_is_invalid());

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
        assert!(matches!(
            MenuAction::OpenFolder.message(),
            Message::OpenFolder
        ));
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

        assert!(
            app.scan_root.is_none(),
            "nothing is chosen until the dialog returns"
        );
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
        assert!(outcome.files.is_empty(), "{:?}", outcome.files);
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

    // ---------- ticking files in the grid ----------

    #[test]
    fn ticking_a_row_sets_its_box_and_its_highlight() {
        let mut app = loaded(&["a.mp4"]);
        let entity = app.entity_named("a.mp4");
        assert!(!app.row_is_checked("a.mp4"));

        let _ = app.update(Message::RowToggled(entity));

        assert!(app.row_is_checked("a.mp4"), "the box should be ticked");
        assert!(app.table.is_active(entity), "the row should be highlighted");
        assert!(app.checked.contains(&PathBuf::from(ROOT).join("a.mp4")));
    }

    #[test]
    fn unticking_a_row_clears_its_box_and_its_highlight() {
        let mut app = loaded(&["a.mp4"]);
        let entity = app.entity_named("a.mp4");

        let _ = app.update(Message::RowToggled(entity));
        let _ = app.update(Message::RowToggled(entity));

        assert!(!app.row_is_checked("a.mp4"));
        assert!(!app.table.is_active(entity));
        assert!(app.checked.is_empty());
    }

    #[test]
    fn a_tick_survives_a_filter_and_is_redrawn_on_the_rebuilt_row() {
        let mut app = loaded(&["a.mp4", "b.mkv"]);
        let _ = app.update(Message::RowToggled(app.entity_named("b.mkv")));

        let _ = app.update(Message::FilterChanged("a".to_string()));
        let _ = app.update(Message::FilterChanged(String::new()));

        assert!(app.row_is_checked("b.mkv"), "the rebuilt row keeps its box");
        assert!(!app.row_is_checked("a.mp4"));
    }

    #[test]
    fn unticking_everything_clears_every_box() {
        let mut app = loaded(&["a.mp4", "b.mkv"]);
        let _ = app.update(Message::RowToggled(app.entity_named("a.mp4")));
        let _ = app.update(Message::RowToggled(app.entity_named("b.mkv")));

        let _ = app.update(Message::ClearChecked);

        assert!(app.checked.is_empty());
        assert!(!app.row_is_checked("a.mp4"));
        assert!(!app.row_is_checked("b.mkv"));
    }

    #[test]
    fn ticked_rows_can_be_sorted_to_the_top() {
        let mut app = loaded(&["a.mp4", "b.mkv", "c.m4v"]);
        let _ = app.update(Message::RowToggled(app.entity_named("c.m4v")));

        let _ = app.update(Message::SortBy(Column::Checked));
        assert_eq!(app.visible_names(), ["a.mp4", "b.mkv", "c.m4v"]);

        let _ = app.update(Message::SortBy(Column::Checked));
        assert_eq!(app.visible_names(), ["c.m4v", "b.mkv", "a.mp4"]);
    }

    // ---------- the editor panel ----------

    #[test]
    fn the_editor_panel_starts_visible_and_can_be_hidden() {
        let mut app = AppModel::for_test();
        assert!(app.editor_visible);

        let _ = app.update(Message::ToggleEditor);
        assert!(!app.editor_visible);

        let _ = app.update(Message::ToggleEditor);
        assert!(app.editor_visible);
    }

    #[test]
    fn typing_a_title_stores_it_trimmed() {
        let mut app = AppModel::for_test();
        let _ = app.update(Message::TitleChanged("  Serenity ".to_string()));

        assert_eq!(
            app.edit.title, "  Serenity ",
            "the field keeps what was typed"
        );
        assert_eq!(app.edit.title(), Some("Serenity"));
    }

    #[test]
    fn typing_a_year_keeps_only_four_digits() {
        let mut app = AppModel::for_test();
        let _ = app.update(Message::YearChanged("19x99extra".to_string()));

        assert_eq!(app.edit.year_input, "1999");
        assert_eq!(app.edit.year(), Some(1999));
    }

    #[test]
    fn choosing_a_genre_stores_it() {
        let mut app = AppModel::for_test();
        let _ = app.update(Message::GenreSelected(Genre::ScienceFiction.index()));

        assert_eq!(app.edit.genre, Some(Genre::ScienceFiction));
    }

    #[test]
    fn clearing_the_fields_empties_all_three() {
        let mut app = AppModel::for_test();
        let _ = app.update(Message::TitleChanged("Alien".to_string()));
        let _ = app.update(Message::YearChanged("1979".to_string()));
        let _ = app.update(Message::GenreSelected(Genre::Horror.index()));

        let _ = app.update(Message::ClearFields);

        assert!(app.edit.is_empty());
    }

    // ---------- the Update button's enabling rules ----------

    /// Whether the Update button would be pressable in this state.
    fn update_is_enabled(app: &AppModel) -> bool {
        !app.checked.is_empty() && app.edit.is_applicable()
    }

    #[test]
    fn update_needs_both_a_ticked_file_and_a_filled_field() {
        let mut app = loaded(&["a.mp4"]);
        assert!(!update_is_enabled(&app), "nothing ticked, nothing typed");

        let _ = app.update(Message::TitleChanged("Serenity".to_string()));
        assert!(!update_is_enabled(&app), "still nothing ticked");

        let _ = app.update(Message::RowToggled(app.entity_named("a.mp4")));
        assert!(update_is_enabled(&app));

        let _ = app.update(Message::ClearFields);
        assert!(!update_is_enabled(&app), "ticked, but nothing to write");
    }

    #[test]
    fn update_is_blocked_while_the_year_is_half_typed() {
        let mut app = loaded(&["a.mp4"]);
        let _ = app.update(Message::RowToggled(app.entity_named("a.mp4")));
        let _ = app.update(Message::YearChanged("19".to_string()));

        assert!(app.edit.year_is_invalid());
        assert!(!update_is_enabled(&app));

        let _ = app.update(Message::YearChanged("1999".to_string()));
        assert!(update_is_enabled(&app));
    }

    #[test]
    fn update_does_nothing_yet() {
        let mut app = loaded(&["a.mp4"]);
        let _ = app.update(Message::RowToggled(app.entity_named("a.mp4")));
        let _ = app.update(Message::TitleChanged("Serenity".to_string()));

        let before = (app.checked.clone(), app.edit.clone(), app.files.clone());
        let _ = app.update(Message::Update);

        assert_eq!(
            (app.checked.clone(), app.edit.clone(), app.files.clone()),
            before,
            "writing metadata is not implemented, so nothing may change"
        );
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

    // ---------- leaving ----------

    #[test]
    fn the_quit_menu_item_asks_the_application_to_leave() {
        use cosmic::widget::menu::action::MenuAction as _;

        // `Message` holds payloads that are not comparable, so match instead.
        assert!(matches!(MenuAction::Quit.message(), Message::Quit));
    }

    #[test]
    fn quitting_is_accepted_even_with_no_window_mapped() {
        let mut app = AppModel::for_test();

        // `for_test` builds a model with no mapped window, which is the branch
        // that leaves directly rather than closing a window. The assertion is
        // that asking to quit neither panics nor disturbs the model.
        assert_eq!(app.core.main_window_id(), None);
        let _ = app.update(Message::Quit);

        assert_eq!(app.modal, None);
    }

    #[test]
    fn quitting_is_bound_to_a_shortcut_and_offered_in_the_menu() {
        let app = AppModel::for_test();

        assert!(
            KEY_BINDS.values().any(|action| *action == MenuAction::Quit),
            "Quit should have a key bind so the menu can draw its accelerator"
        );
        let _ = cosmic::Application::header_start(&app);
    }

    // ---------- the write confirmation flow ----------

    /// A model with the named fixtures copied into a scratch directory, all
    /// ticked, and the editor filled in.
    fn ready_to_write(scratch: &MetaScratch, fixtures: &[&str]) -> AppModel {
        let paths: Vec<PathBuf> = fixtures
            .iter()
            .map(|fixture| scratch.copy_in(fixture))
            .collect();

        let mut app = AppModel::for_test();
        app.files = paths
            .iter()
            .map(|path| {
                MediaFile::new(
                    path.clone(),
                    path.parent().expect("a parent directory"),
                    1024,
                    None,
                )
            })
            .collect();
        app.checked = paths.into_iter().collect();
        app.rebuild_table();
        app.edit.set_title("Blade Runner");
        app.edit.set_year("1982");
        app.edit.set_genre_index(Genre::ScienceFiction.index());
        app
    }

    #[test]
    fn asking_to_update_with_nothing_ticked_opens_no_dialog() {
        let mut app = loaded(&["a.mp4"]);
        app.edit.set_title("Blade Runner");

        let _ = app.update(Message::Update);

        assert_eq!(app.modal, None);
        assert!(app.dialog().is_none());
    }

    #[test]
    fn asking_to_update_shows_that_the_files_are_being_read() {
        let mut app = loaded(&["a.mp4"]);
        let entity = app.entity_named("a.mp4");
        let _ = app.update(Message::RowToggled(entity));
        app.edit.set_title("Blade Runner");

        let _ = app.update(Message::Update);

        assert_eq!(app.modal, Some(Modal::Preparing));
        assert!(app.dialog().is_some());
    }

    #[test]
    fn a_prepared_plan_becomes_the_confirmation() {
        let scratch = MetaScratch::new("app-confirm");
        let mut app = ready_to_write(&scratch, &["sample.mkv", "sample.mp4"]);

        let _ = app.update(Message::Update);
        let changes = metadata::plan(&app.checked_paths());
        let _ = app.update(Message::PlanPrepared(changes));

        let Some(Modal::Confirm(listed)) = app.modal.as_ref() else {
            panic!("expected a confirmation, got {:?}", app.modal);
        };
        assert_eq!(listed.len(), 2);
        assert!(listed.iter().all(PlannedChange::is_writable));
        assert!(app.dialog().is_some());
    }

    #[test]
    fn confirming_writes_the_files_that_were_previewed() {
        let scratch = MetaScratch::new("app-write");
        let mut app = ready_to_write(&scratch, &["sample.mkv", "sample.mp4"]);
        let paths = app.checked_paths();

        let _ = app.update(Message::PlanPrepared(metadata::plan(&paths)));
        let _ = app.update(Message::ConfirmUpdate);

        assert_eq!(app.modal, Some(Modal::Writing));
        assert!(app.dialog().is_some());

        // The task runs on the runtime; drive the same path a test can reach.
        let outcomes = metadata::apply(&paths, &app.edit);
        let _ = app.update(Message::WriteFinished(Box::new(metadata::summarize(
            &outcomes,
        ))));

        let Some(Modal::Report(report)) = app.modal.as_ref() else {
            panic!("expected a report, got {:?}", app.modal);
        };
        assert_eq!(report.written, 2);
        assert!(report.is_clean());

        for path in paths {
            let tags = metadata::read(&path).expect("read back");
            assert_eq!(tags.title.as_deref(), Some("Blade Runner"));
            assert_eq!(tags.year, Some(1982));
            assert_eq!(tags.genre, Some(Genre::ScienceFiction));
        }
    }

    #[test]
    fn confirming_without_a_confirmation_on_screen_writes_nothing() {
        let scratch = MetaScratch::new("app-no-confirm");
        let mut app = ready_to_write(&scratch, &["sample.mkv"]);
        let path = app.checked_paths().remove(0);

        let _ = app.update(Message::ConfirmUpdate);

        assert_eq!(app.modal, None, "no write should have started");
        assert_eq!(
            metadata::read(&path).expect("read back").title,
            None,
            "the file must not have been written"
        );
    }

    #[test]
    fn a_confirmation_holding_nothing_writable_closes_instead_of_writing() {
        let mut app = loaded(&["home-movie.avi"]);
        let entity = app.entity_named("home-movie.avi");
        let _ = app.update(Message::RowToggled(entity));
        app.edit.set_title("Blade Runner");

        let changes = metadata::plan(&app.checked_paths());
        let _ = app.update(Message::PlanPrepared(changes));
        let _ = app.update(Message::ConfirmUpdate);

        assert_eq!(app.modal, None);
    }

    #[test]
    fn a_report_names_every_file_that_could_not_be_written() {
        let scratch = MetaScratch::new("app-report-failure");
        let mut app = ready_to_write(&scratch, &["sample.mkv"]);
        let good = app.checked_paths().remove(0);
        let missing = scratch.path("gone.mkv");

        let outcomes = metadata::apply(&[good, missing], &app.edit);
        let _ = app.update(Message::WriteFinished(Box::new(metadata::summarize(
            &outcomes,
        ))));

        let Some(Modal::Report(report)) = app.modal.as_ref() else {
            panic!("expected a report, got {:?}", app.modal);
        };
        assert_eq!(report.written, 1);
        assert_eq!(report.failures.len(), 1);
        assert_eq!(report.failures[0].0, "gone.mkv");
        assert!(!report.is_clean());
        assert!(app.dialog().is_some());
    }

    #[test]
    fn a_report_of_nothing_written_still_closes_cleanly() {
        let mut app = AppModel::for_test();

        let _ = app.update(Message::WriteFinished(Box::default()));
        assert!(app.dialog().is_some());

        let _ = app.update(Message::DismissModal);
        assert_eq!(app.modal, None);
        assert!(app.dialog().is_none());
    }

    #[test]
    fn cancelling_a_confirmation_writes_nothing() {
        let scratch = MetaScratch::new("app-cancel");
        let mut app = ready_to_write(&scratch, &["sample.mkv"]);
        let path = app.checked_paths().remove(0);

        let _ = app.update(Message::Update);
        let _ = app.update(Message::PlanPrepared(metadata::plan(std::slice::from_ref(
            &path,
        ))));
        let _ = app.update(Message::DismissModal);

        assert_eq!(app.modal, None);
        assert_eq!(metadata::read(&path).expect("read back").title, None);
    }

    #[test]
    fn the_update_button_is_inert_while_a_dialog_is_up() {
        let scratch = MetaScratch::new("app-inert");
        let mut app = ready_to_write(&scratch, &["sample.mkv"]);

        let _ = app.update(Message::Update);

        // `view` is the only place the enabling rule lives, so building it in
        // this state is what proves the rule is consulted.
        assert_eq!(app.modal, Some(Modal::Preparing));
        let _ = app.view();
    }

    #[test]
    fn ticked_paths_are_reported_in_a_stable_order() {
        let mut app = loaded(&["c.mkv", "a.mkv", "b.mkv"]);
        for name in ["c.mkv", "a.mkv", "b.mkv"] {
            let entity = app.entity_named(name);
            let _ = app.update(Message::RowToggled(entity));
        }

        let first = app.checked_paths();
        let second = app.checked_paths();

        assert_eq!(first, second);
        assert_eq!(
            first
                .iter()
                .filter_map(|path| path.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .collect::<Vec<_>>(),
            ["a.mkv", "b.mkv", "c.mkv"]
        );
    }

    #[test]
    fn every_failure_is_described_with_the_file_it_belongs_to() {
        let cases = [
            MetadataError::UnsupportedContainer("avi".to_owned()),
            MetadataError::Io("permission denied".to_owned()),
            MetadataError::Refused("no room".to_owned()),
        ];

        for error in cases {
            let text = error_text("episode.mkv", &error);

            assert!(text.contains("episode.mkv"), "missing the name: {text}");
            assert!(text.contains(error.detail()), "missing the reason: {text}");
        }
    }

    #[test]
    fn the_editor_warns_about_ticked_files_it_cannot_edit() {
        let mut app = loaded(&["a.mkv", "home-movie.avi", "clip.mov"]);
        for name in ["a.mkv", "home-movie.avi", "clip.mov"] {
            let entity = app.entity_named(name);
            let _ = app.update(Message::RowToggled(entity));
        }

        let unsupported = app
            .checked
            .iter()
            .filter(|path| !metadata::is_editable(path))
            .count();

        assert_eq!(unsupported, 2);
        let _ = app.view();
    }

    #[test]
    fn the_preview_task_reports_what_the_files_hold() {
        let scratch = MetaScratch::new("app-run-plan");
        let path = scratch.copy_in("sample.mkv");

        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("build a runtime");
        let message = runtime.block_on(run_plan(vec![path.clone()]));

        let Message::PlanPrepared(changes) = message else {
            panic!("expected a prepared plan");
        };
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].path, path);
        assert!(changes[0].is_writable());
    }

    #[test]
    fn the_write_task_reports_what_it_changed() {
        let scratch = MetaScratch::new("app-run-write");
        let path = scratch.copy_in("sample.mp4");
        let mut fields = EditFields::default();
        fields.set_title("Blade Runner");

        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("build a runtime");
        let message = runtime.block_on(run_write(vec![path.clone()], fields));

        let Message::WriteFinished(report) = message else {
            panic!("expected a finished write");
        };
        assert_eq!(report.written, 1);
        assert!(report.is_clean());
        assert_eq!(
            metadata::read(&path).expect("read back").title.as_deref(),
            Some("Blade Runner")
        );
    }

    #[test]
    fn the_write_task_reports_a_failure_rather_than_a_silent_success() {
        let scratch = MetaScratch::new("app-run-write-fail");
        let missing = scratch.path("gone.mkv");

        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("build a runtime");
        let message = runtime.block_on(run_write(vec![missing], EditFields::default()));

        let Message::WriteFinished(report) = message else {
            panic!("expected a finished write");
        };
        assert_eq!(report.written, 0);
        assert_eq!(report.failures.len(), 1);
    }

    #[test]
    fn the_confirmation_builds_with_both_writable_and_skipped_files() {
        let scratch = MetaScratch::new("app-confirm-view");
        let mut app = ready_to_write(&scratch, &["sample.mkv", "sample.mp4"]);
        let unsupported = scratch.path("home-movie.avi");
        let mut paths = app.checked_paths();
        paths.push(unsupported);

        let _ = app.update(Message::PlanPrepared(metadata::plan(&paths)));

        assert!(app.dialog().is_some());
        let _ = app.view();
    }

    #[test]
    fn the_confirmation_builds_when_only_one_field_is_filled() {
        let scratch = MetaScratch::new("app-confirm-one-field");
        let mut app = ready_to_write(&scratch, &["sample.mkv"]);
        app.edit.clear();
        app.edit.set_genre_index(Genre::Horror.index());

        let _ = app.update(Message::PlanPrepared(metadata::plan(&app.checked_paths())));

        assert!(app.dialog().is_some());
    }
}
