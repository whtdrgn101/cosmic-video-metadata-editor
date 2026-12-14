// SPDX-License-Identifier: MPL-2.0

//! The COSMIC application shell: window chrome, state, and the file library view.

use crate::config::Config;
use crate::fl;
use crate::media::metadata::NameProblem;
use crate::media::{
    Column, EditFields, Genre, MediaFile, MediaTags, MetadataError, Patterns, PlannedChange,
    Provider, ScanOutcome, WriteOutcome, WriteReport, metadata, naming, nfo, scanner,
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

/// Width of the metadata editor panel.
///
/// Fixed rather than a fraction of the window, because it is a form: its
/// fields gain nothing from stretching across half a widescreen monitor, while
/// the file table genuinely does benefit from the width. The table takes
/// whatever is left.
///
/// Wide enough for the two-column rows — season beside episode, provider
/// beside identifier — to hold a readable label each.
const EDITOR_PANEL_WIDTH: f32 = 320.0;

/// Horizontal space a vertical scrollbar needs left clear for it.
///
/// `widget::scrollable::vertical` builds its scrollbar with `width(8)` and
/// `padding(8)`, and iced draws it *over* the content rather than taking the
/// space out of the layout — so a `Length::Fill` field inside a scrollable
/// runs underneath it. Nothing in libcosmic exposes the total, so it is
/// spelled out here: if that scrollbar is ever restyled, this is the number to
/// revisit.
///
/// Reserved as padding *inside* the scrollable. Padding on the container
/// around it does not help, because the scrollbar is drawn within the
/// scrollable's own bounds.
const SCROLLBAR_GUTTER: f32 = 24.0;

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
    /// Set whether the ticked files are numbered as consecutive episodes.
    SeriesSet(bool),
    /// The season field changed.
    SeasonChanged(String),
    /// The starting-episode field changed.
    EpisodeChanged(String),
    /// Set whether files are renamed to match the title being written.
    RenameSet(bool),
    /// Set whether a `.nfo` sidecar is written beside each file.
    NfoSet(bool),
    /// The plot field changed.
    PlotChanged(String),
    /// The sort-title field changed.
    SortTitleChanged(String),
    /// A metadata provider was chosen, by its index in `Provider::ALL`.
    ProviderSelected(usize),
    /// The provider identifier field changed.
    ProviderIdChanged(String),
    /// A naming pattern was edited in the settings page.
    PatternChanged(PatternField, String),
    /// Restore every naming pattern to its default.
    PatternsReset,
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

    const APP_ID: &'static str = "io.github.whtdrgn101.cosmic-video-metadata-editor";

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

        // The application icon, at the far left of the header bar. Purely
        // decorative: it identifies the window and carries no action, so it is
        // a plain icon rather than a button. The header bar spaces its own
        // start elements, so no padding is needed here.
        let app_icon = icon::icon(icon::from_svg_bytes(APP_ICON)).size(24);

        vec![app_icon.into(), menu::bar(vec![file_menu]).into()]
    }

    /// Elements to pack at the end of the header bar.
    ///
    /// Settings and About are icon buttons here rather than entries in a View
    /// menu, which is where a COSMIC application keeps them. There is no
    /// separate way back out, and none is needed: `toggle_context_page` reads
    /// a second press on the page already showing as a request to close it.
    fn header_end(&self) -> Vec<Element<'_, Self::Message>> {
        vec![
            self.drawer_button(
                "emblem-system-symbolic",
                fl!("settings"),
                ContextPage::Settings,
            ),
            self.drawer_button("help-about-symbolic", fl!("about"), ContextPage::About),
        ]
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
            ContextPage::Settings => context_drawer::context_drawer(
                self.settings_page(),
                Message::ToggleContextPage(ContextPage::Settings),
            )
            .title(fl!("settings")),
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

            Message::FolderPicked(path) => return self.adopt_folder(path),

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

            // One block: every arm here only puts a typed value into the
            // editor's fields, and none of them starts any work.
            Message::TitleChanged(title) => self.edit.set_title(title),
            Message::YearChanged(year) => self.edit.set_year(&year),
            Message::GenreSelected(index) => self.edit.set_genre_index(index),
            Message::SeriesSet(sequence) => self.edit.set_sequence_as_series(sequence),
            Message::SeasonChanged(season) => self.edit.set_season(&season),
            Message::EpisodeChanged(episode) => self.edit.set_episode(&episode),
            Message::RenameSet(rename) => self.edit.set_rename_files(rename),
            Message::NfoSet(write) => self.edit.set_write_nfo(write),
            Message::PlotChanged(plot) => self.edit.set_plot(plot),
            Message::SortTitleChanged(sort_title) => self.edit.set_sort_title(sort_title),
            Message::ProviderSelected(index) => self.edit.set_provider_index(index),
            Message::ProviderIdChanged(id) => self.edit.set_provider_id(&id),
            Message::ClearFields => self.edit.clear(),
            Message::PatternChanged(field, pattern) => self.set_pattern(field, pattern),
            Message::PatternsReset => self.reset_patterns(),

            Message::Update => return self.prepare_update(),

            Message::PlanPrepared(changes) => self.modal = Some(Modal::Confirm(changes)),

            Message::ConfirmUpdate => return self.write_update(),

            Message::WriteFinished(report) => return self.finish_write(*report),

            Message::DismissModal => self.modal = None,

            Message::Quit => return self.quit(),

            Message::ToggleContextPage(context_page) => self.toggle_context_page(context_page),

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

        let blocked = self
            .blocking_problem()
            .map(|text| widget::text::caption(text).class(cosmic::theme::Text::Accent));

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
                (checked > 0 && self.edit_is_applicable() && self.modal.is_none())
                    .then_some(Message::Update),
            );

        let clear = widget::button::text(fl!("clear-fields"))
            .width(Length::Fill)
            .on_press_maybe((!self.edit.is_empty()).then_some(Message::ClearFields));

        widget::column::with_capacity(20)
            .push(widget::text::title4(fl!("editor-title")))
            .push(title)
            .push(year)
            .push_maybe(year_error)
            .push(genre)
            .push(widget::divider::horizontal::default())
            .push(self.naming_controls())
            .push(widget::divider::horizontal::default())
            .push(self.sidecar_controls())
            .push(widget::divider::horizontal::default())
            .push(self.provider_controls())
            .push(widget::divider::horizontal::default())
            .push(summary)
            .push_maybe(unsupported)
            .push_maybe(blocked)
            .push(update)
            .push(clear)
            .spacing(spacing.space_s)
            .padding(scrollbar_gutter())
            .apply(widget::scrollable::vertical)
            .height(Length::Fill)
            .apply(widget::container)
            .class(cosmic::theme::Container::Card)
            .padding(spacing.space_s)
            .width(Length::Fixed(EDITOR_PANEL_WIDTH))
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

        cosmic::task::future(run_plan(paths, self.edit.clone(), self.patterns()))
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

        let changes: Vec<PlannedChange> = changes.clone();

        if !changes.iter().any(PlannedChange::is_writable) {
            self.modal = None;
            return Task::none();
        }

        let fields = self.edit.clone();
        self.modal = Some(Modal::Writing);

        cosmic::task::future(run_write(changes, fields))
    }

    /// Take the write's report, adopt whatever it renamed, and refresh the
    /// grid so the library agrees with the disk.
    fn finish_write(&mut self, report: WriteReport) -> Task<cosmic::Action<Message>> {
        self.adopt_renames(&report.renamed);

        let touched = !report.is_empty();
        self.modal = Some(Modal::Report(report));

        // A write changes modification times, and a rename changes names, so
        // the only honest way to show the result is to look again. Skipped
        // when nothing was written, which would make the walk pure waste.
        if let (true, Some(root)) = (touched, self.scan_root.clone()) {
            self.scanning = true;
            return self.scan_task(root);
        }

        Task::none()
    }

    /// Point the library at the names the write gave the files.
    ///
    /// Done here rather than left to the rescan because the grid *and*
    /// `AppModel::checked` are both keyed by path. Without it a renamed file's
    /// tick would be dropped as missing when the scan came back, and until it
    /// did the row would still show a name that no longer exists.
    ///
    /// The modification time is left as it was; the rescan that follows is
    /// what corrects it.
    fn adopt_renames(&mut self, renamed: &[(PathBuf, PathBuf)]) {
        if renamed.is_empty() {
            return;
        }

        let moved: HashMap<&PathBuf, &PathBuf> =
            renamed.iter().map(|(from, to)| (from, to)).collect();
        let scan_root = self.scan_root.clone();

        for file in &mut self.files {
            let Some(destination) = moved.get(&file.path) else {
                continue;
            };

            // `MediaFile::new` measures the folder column against the scan
            // root, so it has to be given the root and not the parent.
            let root = scan_root
                .as_deref()
                .or_else(|| destination.parent())
                .unwrap_or(destination);

            *file = MediaFile::new((*destination).clone(), root, file.size, file.modified);
        }

        for (from, to) in renamed {
            if self.checked.remove(from) {
                self.checked.insert(to.clone());
            }
        }

        self.rebuild_table();
    }

    /// How many ticked files this application could actually edit.
    ///
    /// The episode sequence is numbered over these, not over every tick, so a
    /// stray `.avi` in the selection neither consumes an episode number nor
    /// drags the range past the end of the numbering.
    fn editable_checked(&self) -> usize {
        self.checked
            .iter()
            .filter(|path| metadata::is_editable(path))
            .count()
    }

    /// The first and last episode number the current selection would get.
    ///
    /// `None` when the selection is not a sequence, or when the numbers needed
    /// to work it out are not in the fields yet.
    fn sequence_range(&self) -> Option<(String, String)> {
        if !self.edit.sequence_as_series {
            return None;
        }

        let count = self.editable_checked();
        let first = self.edit.episode_at(0)?;
        let last = self.edit.episode_at(count.saturating_sub(1))?;

        Some((naming::pad(first), naming::pad(last)))
    }

    /// Whether the editor's values could be written as they stand.
    ///
    /// `EditFields::is_applicable_to` decides what the fields alone can say;
    /// [`AppModel::blocking_problem`] adds the rules that need the configured
    /// patterns and the selection. Both are consulted here so the button and
    /// the sentence under it can never disagree about whether a write is
    /// possible — if there is a reason to show, there is no write.
    fn edit_is_applicable(&self) -> bool {
        self.edit.is_applicable_to(self.editable_checked()) && self.blocking_problem().is_none()
    }

    /// Why the editor's values cannot be applied, in the user's words.
    ///
    /// Only one reason is shown: the first thing to fix. Reporting all of them
    /// at once would be a wall of text for a panel this narrow.
    fn blocking_problem(&self) -> Option<String> {
        if self.edit.title_is_required() {
            return Some(fl!("needs-title"));
        }
        if self.edit.title_is_unusable_as_a_name() {
            return Some(fl!("title-unusable"));
        }
        if self.year_is_required() {
            return Some(fl!("needs-year"));
        }
        if self.provider_id_is_required() {
            return Some(fl!("needs-provider-id"));
        }
        if self.provider_id_is_ambiguous() {
            return Some(fl!("provider-id-one-file"));
        }
        if self.edit.series_is_invalid() {
            return Some(fl!("needs-numbers"));
        }
        if self.edit.sequence_overflows(self.editable_checked()) {
            return Some(fl!("sequence-too-long", max = naming::MAX_NUMBER));
        }

        None
    }

    /// A header-bar button that puts `page` in the context drawer.
    ///
    /// Marked selected while its own page is the one showing, so the header
    /// says which drawer is open instead of leaving the user to work it out,
    /// and labelled by a tooltip because an icon alone does not say what it
    /// opens.
    fn drawer_button(
        &self,
        icon_name: &'static str,
        label: String,
        page: ContextPage,
    ) -> Element<'_, Message> {
        let showing = self.core.window.show_context && self.context_page == page;

        tooltip(
            widget::button::icon(icon::from_name(icon_name).size(16))
                .selected(showing)
                .on_press(Message::ToggleContextPage(page)),
            widget::text::body(label),
            tooltip::Position::Bottom,
        )
        .into()
    }

    /// Point the library at a newly chosen folder and start scanning it.
    ///
    /// Everything about the previous folder goes, ticks included: a tick is a
    /// path, and a path from another folder would be a promise to edit a file
    /// the user can no longer see.
    fn adopt_folder(&mut self, path: PathBuf) -> Task<cosmic::Action<Message>> {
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

        Task::batch([self.scan_task(path), self.update_title()])
    }

    /// Whether a pattern that is about to be applied asks for `token`.
    ///
    /// Only the patterns that will actually be used count: the title pattern
    /// needs a title to compose from, and the file pattern is used only when
    /// renaming was asked for. A pattern nobody is about to apply can name
    /// whatever it likes without that being the user's problem yet.
    fn pattern_in_use_wants(&self, token: &str) -> bool {
        let patterns = self.patterns();
        let episodic = self.edit.is_episodic();

        let in_title = self.edit.title().is_some()
            && naming::uses_token(patterns.title_pattern(episodic), token);
        let in_name =
            self.edit.rename_files && naming::uses_token(patterns.file_pattern(episodic), token);

        in_title || in_name
    }

    /// Whether a pattern that is about to be used asks for a year nobody has
    /// typed.
    ///
    /// `%Year%` expands to nothing when the field is empty, so a Jellyfin-style
    /// `%Title% (%Year%)` would quietly produce `Serenity ()`. Refusing with a
    /// reason is better than writing that: both the year and the pattern are
    /// the user's, so either one is a fix they can make.
    ///
    /// A half-typed year is not reported here. The field already shows its own
    /// range error, and `EditFields::is_applicable_to` already refuses it, so
    /// saying it twice in two different ways would only be confusing.
    fn year_is_required(&self) -> bool {
        !self.edit.year_is_invalid()
            && self.edit.year().is_none()
            && self.pattern_in_use_wants(naming::TOKEN_YEAR)
    }

    /// Whether a pattern asks for a provider identifier that is not there.
    ///
    /// The same rule as [`AppModel::year_is_required`], for the same reason:
    /// `Serenity [].mkv` is not a name to write, and a malformed identifier is
    /// reported by the field itself rather than twice over.
    fn provider_id_is_required(&self) -> bool {
        !self.edit.provider_id_is_invalid()
            && self.edit.provider_id().is_none()
            && self.pattern_in_use_wants(naming::TOKEN_PROVIDER_ID)
    }

    /// Whether one provider identifier is about to be stamped onto several
    /// files.
    ///
    /// Every other field in the editor is one value broadcast over the whole
    /// ticked selection. An identifier cannot work that way: it names one film
    /// or one episode. Jellyfin reads an identifier on an episode file as that
    /// episode's own, so even a series cannot share one — giving ten episodes
    /// the same identifier would point all ten at one entry.
    ///
    /// So this is refused rather than resolved. Numbering is the only field
    /// that varies per file, and it varies because a sequence can be derived;
    /// a set of identifiers cannot be.
    fn provider_id_is_ambiguous(&self) -> bool {
        self.edit.provider_id().is_some()
            && self.pattern_in_use_wants(naming::TOKEN_PROVIDER_ID)
            && self.editable_checked() > 1
    }

    /// Shows `page` in the context drawer, or closes the drawer if it is
    /// already the page on show.
    ///
    /// Asking for the page you are already looking at is how the menu entry
    /// doubles as a way back out.
    fn toggle_context_page(&mut self, page: ContextPage) {
        if self.context_page == page {
            self.core.window.show_context = !self.core.window.show_context;
        } else {
            self.context_page = page;
            self.core.window.show_context = true;
        }
    }

    /// The naming patterns in force, read from the configuration.
    fn patterns(&self) -> Patterns {
        self.config.patterns()
    }

    /// Stores one edited naming pattern.
    ///
    /// Stored as typed, including while it is half-written: a pattern is only
    /// interpreted when it is used, so an in-progress edit costs nothing.
    fn set_pattern(&mut self, field: PatternField, pattern: String) {
        field.set(&mut self.config, pattern);
        self.store_config();
    }

    /// Restores every naming pattern to its default.
    fn reset_patterns(&mut self) {
        let defaults = Config::default();

        for field in PatternField::ALL {
            field.set(&mut self.config, field.get(&defaults).to_owned());
        }

        self.store_config();
    }

    /// Whether any naming pattern differs from its default.
    fn patterns_are_customized(&self) -> bool {
        let defaults = Config::default();

        PatternField::ALL
            .iter()
            .any(|field| field.get(&self.config) != field.get(&defaults))
    }

    /// The series and renaming controls, which together decide the new name.
    ///
    /// Split out of [`AppModel::editor_panel`] because the two switches, their
    /// number fields and their explanations are one idea, not five.
    fn naming_controls(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();

        let numbers = self.edit.sequence_as_series.then(|| {
            widget::row::with_capacity(2)
                .push(
                    widget::text_input(fl!("field-season-placeholder"), &self.edit.season_input)
                        .label(fl!("field-season"))
                        .on_input(Message::SeasonChanged)
                        .width(Length::Fill),
                )
                .push(
                    widget::text_input(fl!("field-episode-placeholder"), &self.edit.episode_input)
                        .label(fl!("field-episode"))
                        .on_input(Message::EpisodeChanged)
                        .width(Length::Fill),
                )
                .spacing(spacing.space_xs)
        });

        // Spells out the increment before the dialog does, so the switch's
        // effect is not a surprise.
        let sequence_note = self.sequence_range().map(|(first, last)| {
            widget::text::caption(fl!("sequence-range", first = first, last = last))
        });

        let rename_note = self
            .edit
            .rename_files
            .then(|| widget::text::caption(fl!("rename-note")));

        widget::column::with_capacity(5)
            .push(
                // `Toggler` defaults to no gap between label and switch.
                widget::toggler(self.edit.sequence_as_series)
                    .label(fl!("sequence-as-series"))
                    .spacing(spacing.space_xs)
                    .on_toggle(Message::SeriesSet),
            )
            .push_maybe(numbers)
            .push_maybe(sequence_note)
            .push(
                widget::toggler(self.edit.rename_files)
                    .label(fl!("rename-files"))
                    .spacing(spacing.space_xs)
                    .on_toggle(Message::RenameSet),
            )
            .push_maybe(rename_note)
            .spacing(spacing.space_s)
            .into()
    }

    /// The sidecar switch and the fields only a sidecar carries.
    ///
    /// Its own group, because it is its own promise: the other controls change
    /// what a file says or what it is called, and this one puts a new file in
    /// the user's folder.
    fn sidecar_controls(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();

        // Only shown with the switch on, because these are the fields no
        // container carries usefully: Jellyfin reads a plot and a sort title
        // out of a sidecar, and very nearly never out of an MKV.
        let fields = self.edit.write_nfo.then(|| {
            widget::column::with_capacity(2)
                .push(
                    widget::text_input(fl!("field-sort-title-placeholder"), &self.edit.sort_title)
                        .label(fl!("field-sort-title"))
                        .on_input(Message::SortTitleChanged)
                        .width(Length::Fill),
                )
                .push(
                    widget::text_input(fl!("field-plot-placeholder"), &self.edit.plot)
                        .label(fl!("field-plot"))
                        .on_input(Message::PlotChanged)
                        .width(Length::Fill),
                )
                .spacing(spacing.space_xs)
        });

        let note = self
            .edit
            .write_nfo
            .then(|| widget::text::caption(fl!("nfo-note")));

        widget::column::with_capacity(3)
            .push(
                widget::toggler(self.edit.write_nfo)
                    .label(fl!("write-nfo"))
                    .spacing(spacing.space_xs)
                    .on_toggle(Message::NfoSet),
            )
            .push_maybe(note)
            .push_maybe(fields)
            .spacing(spacing.space_s)
            .into()
    }

    /// The provider and its identifier.
    ///
    /// Grouped with the naming controls rather than beside the title because
    /// an identifier does nothing on its own: it reaches a file only through a
    /// pattern that asks for it, or through a sidecar.
    fn provider_controls(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();

        let provider = widget::row::with_capacity(2)
            .push(
                widget::column::with_capacity(2)
                    .push(widget::text::body(fl!("field-provider")))
                    .push(
                        widget::dropdown(
                            &Provider::LABELS[..],
                            Some(self.edit.provider.index()),
                            Message::ProviderSelected,
                        )
                        .width(Length::Fill),
                    )
                    .spacing(spacing.space_xxs)
                    .width(Length::FillPortion(2)),
            )
            .push(
                widget::text_input(
                    fl!("field-provider-id-placeholder"),
                    &self.edit.provider_id_input,
                )
                .label(fl!("field-provider-id"))
                .on_input(Message::ProviderIdChanged)
                .width(Length::FillPortion(3)),
            )
            .spacing(spacing.space_xs)
            .align_y(Alignment::End);

        let error = self.edit.provider_id_is_invalid().then(|| {
            widget::text::caption(fl!(
                "field-provider-id-invalid",
                provider = self.edit.provider.label()
            ))
            .class(cosmic::theme::Text::Accent)
        });

        let note = self
            .edit
            .provider_id()
            .is_some()
            .then(|| widget::text::caption(fl!("provider-note")));

        widget::column::with_capacity(3)
            .push(provider)
            .push_maybe(error)
            .push_maybe(note)
            .spacing(spacing.space_s)
            .into()
    }

    /// The settings shown in the context drawer.
    ///
    /// Each pattern is stored as it is typed, so an in-progress edit is never
    /// lost; a pattern left empty falls back to its default when used, which
    /// is why the default is also the field's placeholder.
    fn settings_page(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();

        let mut fields =
            widget::column::with_capacity(PatternField::ALL.len() + 3).spacing(spacing.space_s);

        fields = fields.push(widget::text::body(fl!("settings-patterns")));
        fields = fields.push(widget::text::caption(fl!(
            "settings-tokens",
            tokens = naming::TOKENS
                .iter()
                .map(|token| format!("%{token}%"))
                .collect::<Vec<String>>()
                .join("  ")
        )));

        for field in PatternField::ALL {
            fields = fields.push(
                widget::text_input(field.default_pattern(), field.get(&self.config))
                    .label(field.label())
                    .on_input(move |pattern| Message::PatternChanged(field, pattern))
                    .width(Length::Fill),
            );
        }

        fields
            .push(
                widget::button::standard(fl!("settings-reset")).on_press_maybe(
                    self.patterns_are_customized()
                        .then_some(Message::PatternsReset),
                ),
            )
            .padding(scrollbar_gutter())
            .apply(widget::scrollable::vertical)
            .into()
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
        let mut column = widget::column::with_capacity(7).spacing(spacing.space_xxs);

        column = column.push(widget::text::body(fl!("confirm-values")));

        // While sequencing, the title differs per file, so the shared summary
        // shows the season and the span instead and each file lists its own.
        if let (true, Some(season)) = (self.edit.is_episodic(), self.edit.season()) {
            column = column.push(field_row(&fl!("field-season"), &naming::pad(season)));

            if let Some((first, last)) = self.sequence_range() {
                column = column.push(field_row(
                    &fl!("field-episode"),
                    &fl!("sequence-span", first = first, last = last),
                ));
            }
        } else if let Some(title) = self.edit.title() {
            column = column.push(field_row(&fl!("field-title"), title));
        }
        if let Some(year) = self.edit.year() {
            column = column.push(field_row(&fl!("field-year"), &year.to_string()));
        }
        if let Some(genre) = self.edit.genre {
            column = column.push(field_row(&fl!("field-genre"), genre.label()));
        }

        if self.edit.rename_files {
            column = column.push(
                widget::text::caption(fl!("confirm-renaming")).class(cosmic::theme::Text::Accent),
            );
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

            let new_title = change.new_title.as_ref().map(|title| {
                widget::text::caption(fl!("confirm-new-title", title = title.clone()))
            });

            // The rename is the destructive half of the change, so it is
            // called out rather than listed in the same grey as the rest.
            let new_name = change.new_name().map(|name| {
                widget::text::caption(fl!("confirm-new-name", name = name.to_owned()))
                    .class(cosmic::theme::Text::Accent)
            });

            // A sidecar is a new file in the user's folder, so it is named
            // here rather than left to be discovered.
            let sidecar = change
                .nfo_name()
                .map(|name| widget::text::caption(fl!("confirm-new-nfo", name = name)));

            listed = listed.push(
                widget::column::with_capacity(5)
                    .push(widget::text::body(change.file_name()))
                    .push(widget::text::caption(current))
                    .push_maybe(new_title)
                    .push_maybe(new_name)
                    .push_maybe(sidecar),
            );
        }

        for change in changes.iter().filter(|change| !change.is_writable()) {
            let reason = match (
                change.current.as_ref(),
                change.problem.as_ref(),
                change.nfo_problem.as_ref(),
            ) {
                (Err(error), _, _) => Some(error_text(&change.file_name(), error)),
                (_, Some(problem), _) => Some(name_problem_text(&change.file_name(), problem)),
                (_, _, Some(problem)) => Some(nfo_problem_text(&change.file_name(), problem)),
                (Ok(_), None, None) => None,
            };

            if let Some(reason) = reason {
                listed =
                    listed.push(widget::text::caption(reason).class(cosmic::theme::Text::Accent));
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

/// A file name and why it cannot be given the name its pattern produced.
fn name_problem_text(name: &str, problem: &NameProblem) -> String {
    let wanted = problem.name().to_owned();

    match problem {
        NameProblem::Unusable(_) => fl!("error-name-unusable", name = name, wanted = wanted),
        NameProblem::Duplicate(_) => fl!("error-name-duplicate", name = name, wanted = wanted),
        NameProblem::Taken(_) => fl!("error-name-taken", name = name, wanted = wanted),
    }
}

/// Padding that leaves a vertical scrollbar its own column.
///
/// Right-hand side only: the content is already inset by the container around
/// it, and padding anywhere else here would double that up.
fn scrollbar_gutter() -> cosmic::iced::Padding {
    cosmic::iced::Padding {
        top: 0.0,
        right: SCROLLBAR_GUTTER,
        bottom: 0.0,
        left: 0.0,
    }
}

/// A file name and why its sidecar cannot be written.
fn nfo_problem_text(name: &str, problem: &nfo::Problem) -> String {
    match problem {
        nfo::Problem::Duplicate(_) => {
            fl!("error-nfo-duplicate", name = name, wanted = problem.name())
        }
        nfo::Problem::Exists(_) => {
            fl!("error-nfo-exists", name = name, wanted = problem.name())
        }
        nfo::Problem::Unusable => fl!("error-nfo-unusable", name = name),
    }
}

/// Reads the ticked files' current metadata and works out what each becomes,
/// on the blocking pool.
///
/// Named, like [`run_scan`], so a test runtime can drive the whole path.
async fn run_plan(paths: Vec<PathBuf>, fields: EditFields, patterns: Patterns) -> Message {
    let changes = tokio::task::spawn_blocking(move || metadata::plan(&paths, &fields, &patterns))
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
async fn run_write(changes: Vec<PlannedChange>, fields: EditFields) -> Message {
    let fallback: Vec<PathBuf> = changes
        .iter()
        .filter(|change| change.is_writable())
        .map(|change| change.path.clone())
        .collect();

    let outcomes = tokio::task::spawn_blocking(move || metadata::apply(&changes, &fields))
        .await
        .unwrap_or_else(|why| {
            eprintln!("metadata write task failed: {why}");

            let detail = why.to_string();

            fallback
                .into_iter()
                .map(|path| WriteOutcome {
                    path,
                    renamed_to: None,
                    result: Err(MetadataError::Io(detail.clone())),
                })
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
    /// The naming patterns, and anything else worth keeping between runs.
    Settings,
}

/// Which naming pattern a settings field edits.
///
/// One enum rather than four messages keeps the settings page a loop over
/// [`PatternField::ALL`], so adding a pattern is a variant and nothing else.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PatternField {
    /// The metadata title of a film.
    MovieTitle,
    /// The metadata title of an episode.
    EpisodeTitle,
    /// The file name of a film.
    MovieFile,
    /// The file name of an episode.
    EpisodeFile,
}

impl PatternField {
    /// Every pattern, in the order the settings page shows them.
    pub const ALL: [Self; 4] = [
        Self::MovieTitle,
        Self::EpisodeTitle,
        Self::MovieFile,
        Self::EpisodeFile,
    ];

    /// The label for this pattern's field.
    fn label(self) -> String {
        match self {
            Self::MovieTitle => fl!("pattern-movie-title"),
            Self::EpisodeTitle => fl!("pattern-episode-title"),
            Self::MovieFile => fl!("pattern-movie-file"),
            Self::EpisodeFile => fl!("pattern-episode-file"),
        }
    }

    /// This pattern as currently stored.
    fn get(self, config: &Config) -> &str {
        match self {
            Self::MovieTitle => &config.movie_title_pattern,
            Self::EpisodeTitle => &config.episode_title_pattern,
            Self::MovieFile => &config.movie_file_pattern,
            Self::EpisodeFile => &config.episode_file_pattern,
        }
    }

    /// Stores `pattern` as this pattern's value.
    fn set(self, config: &mut Config, pattern: String) {
        match self {
            Self::MovieTitle => config.movie_title_pattern = pattern,
            Self::EpisodeTitle => config.episode_title_pattern = pattern,
            Self::MovieFile => config.movie_file_pattern = pattern,
            Self::EpisodeFile => config.episode_file_pattern = pattern,
        }
    }

    /// This pattern's default, shown as the field's placeholder.
    fn default_pattern(self) -> &'static str {
        match self {
            Self::MovieTitle => naming::DEFAULT_MOVIE_TITLE,
            Self::EpisodeTitle => naming::DEFAULT_EPISODE_TITLE,
            Self::MovieFile => naming::DEFAULT_MOVIE_FILE,
            Self::EpisodeFile => naming::DEFAULT_EPISODE_FILE,
        }
    }
}

/// Actions reachable from the menu bar and keyboard shortcuts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MenuAction {
    OpenFolder,
    Rescan,
    ToggleRecursive,
    Quit,
}

impl menu::action::MenuAction for MenuAction {
    type Message = Message;

    fn message(&self) -> Self::Message {
        match self {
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
    fn both_drawers_are_reachable_from_the_header_bar() {
        let mut app = AppModel::for_test();

        // Two buttons: settings, then about. They build in every combination
        // of which page is showing, which is what `selected` is read from.
        assert_eq!(cosmic::Application::header_end(&app).len(), 2);

        for page in [ContextPage::Settings, ContextPage::About] {
            let _ = app.update(Message::ToggleContextPage(page));

            assert_eq!(app.context_page, page);
            assert!(app.core.window.show_context);
            assert_eq!(cosmic::Application::header_end(&app).len(), 2);
        }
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
        let _ = app.header_end();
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
            "io.github.whtdrgn101.cosmic-video-metadata-editor-test",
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
        !app.checked.is_empty() && app.edit_is_applicable()
    }

    /// The plan the application itself would build for its ticked files.
    ///
    /// Tests go through this rather than calling `metadata::plan` directly so
    /// that the editor's fields and the configured patterns are always the ones
    /// the running application would have used.
    fn plan_for(app: &AppModel) -> Vec<PlannedChange> {
        metadata::plan(&app.checked_paths(), &app.edit, &app.patterns())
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
        let changes = plan_for(&app);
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

        let changes = plan_for(&app);
        let _ = app.update(Message::PlanPrepared(changes.clone()));
        let _ = app.update(Message::ConfirmUpdate);

        assert_eq!(app.modal, Some(Modal::Writing));
        assert!(app.dialog().is_some());

        // The task runs on the runtime; drive the same path a test can reach.
        let outcomes = metadata::apply(&changes, &app.edit);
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

        let changes = plan_for(&app);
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

        // The missing file is claimed to have been readable when the plan was
        // made. Planning it honestly would mark it unwritable and skip it, and
        // this test is about the report naming a write that actually failed.
        let changes = vec![
            PlannedChange {
                path: good,
                current: Ok(MediaTags::default()),
                new_title: Some("Blade Runner".to_owned()),
                rename_to: None,
                problem: None,
                nfo: None,
                nfo_problem: None,
            },
            PlannedChange {
                path: missing,
                current: Ok(MediaTags::default()),
                new_title: Some("Blade Runner".to_owned()),
                rename_to: None,
                problem: None,
                nfo: None,
                nfo_problem: None,
            },
        ];

        let outcomes = metadata::apply(&changes, &app.edit);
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
        let _ = app.update(Message::PlanPrepared(metadata::plan(
            std::slice::from_ref(&path),
            &app.edit,
            &app.patterns(),
        )));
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
        let message = runtime.block_on(run_plan(
            vec![path.clone()],
            EditFields::default(),
            Patterns::default(),
        ));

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
        let changes = metadata::plan(std::slice::from_ref(&path), &fields, &Patterns::default());
        let message = runtime.block_on(run_write(changes, fields));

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

        // Hand-built rather than planned: planning would mark a missing file
        // unwritable and skip it, so the only way to reach the write failure
        // itself is to claim the file was readable when the plan was made.
        let changes = vec![PlannedChange {
            path: missing,
            current: Ok(MediaTags::default()),
            new_title: None,
            rename_to: None,
            problem: None,
            nfo: None,
            nfo_problem: None,
        }];

        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("build a runtime");
        let message = runtime.block_on(run_write(changes, EditFields::default()));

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

        let _ = app.update(Message::PlanPrepared(metadata::plan(
            &paths,
            &app.edit,
            &app.patterns(),
        )));

        assert!(app.dialog().is_some());
        let _ = app.view();
    }

    #[test]
    fn the_confirmation_builds_when_only_one_field_is_filled() {
        let scratch = MetaScratch::new("app-confirm-one-field");
        let mut app = ready_to_write(&scratch, &["sample.mkv"]);
        app.edit.clear();
        app.edit.set_genre_index(Genre::Horror.index());

        let changes = plan_for(&app);
        let _ = app.update(Message::PlanPrepared(changes));

        assert!(app.dialog().is_some());
    }

    // ---------- series sequencing and renaming ----------

    #[test]
    fn the_series_switch_and_its_numbers_land_in_the_fields() {
        let mut app = AppModel::for_test();

        let _ = app.update(Message::SeriesSet(true));
        let _ = app.update(Message::SeasonChanged("2".to_owned()));
        let _ = app.update(Message::EpisodeChanged("5".to_owned()));

        assert!(app.edit.sequence_as_series);
        assert_eq!(app.edit.season(), Some(2));
        assert_eq!(app.edit.episode(), Some(5));

        let _ = app.update(Message::SeriesSet(false));
        assert!(!app.edit.sequence_as_series);
    }

    #[test]
    fn the_rename_switch_lands_in_the_fields() {
        let mut app = AppModel::for_test();

        let _ = app.update(Message::RenameSet(true));
        assert!(app.edit.rename_files);

        let _ = app.update(Message::RenameSet(false));
        assert!(!app.edit.rename_files);
    }

    #[test]
    fn the_number_fields_refuse_anything_that_is_not_a_number() {
        let mut app = AppModel::for_test();

        let _ = app.update(Message::SeasonChanged("s2".to_owned()));
        let _ = app.update(Message::EpisodeChanged("e5".to_owned()));

        assert_eq!(app.edit.season_input, "2");
        assert_eq!(app.edit.episode_input, "5");

        // Text with no digits in it leaves nothing behind.
        let _ = app.update(Message::SeasonChanged("season two".to_owned()));
        assert_eq!(app.edit.season_input, "");
    }

    #[test]
    fn the_range_shown_covers_every_editable_ticked_file() {
        let mut app = loaded(&["a.mp4", "b.mkv", "c.mkv"]);
        for name in ["a.mp4", "b.mkv", "c.mkv"] {
            let entity = app.entity_named(name);
            let _ = app.update(Message::RowToggled(entity));
        }

        let _ = app.update(Message::SeriesSet(true));
        let _ = app.update(Message::SeasonChanged("1".to_owned()));
        let _ = app.update(Message::EpisodeChanged("1".to_owned()));

        assert_eq!(
            app.sequence_range(),
            Some(("01".to_owned(), "03".to_owned()))
        );
    }

    #[test]
    fn a_file_this_app_cannot_edit_is_left_out_of_the_range() {
        // The `.avi` is ticked but unsupported, so it takes no episode number
        // and the range must not stretch to cover it.
        let mut app = loaded(&["a.mp4", "home-movie.avi"]);
        for name in ["a.mp4", "home-movie.avi"] {
            let entity = app.entity_named(name);
            let _ = app.update(Message::RowToggled(entity));
        }

        let _ = app.update(Message::SeriesSet(true));
        let _ = app.update(Message::SeasonChanged("1".to_owned()));
        let _ = app.update(Message::EpisodeChanged("1".to_owned()));

        assert_eq!(app.editable_checked(), 1);
        assert_eq!(
            app.sequence_range(),
            Some(("01".to_owned(), "01".to_owned()))
        );
    }

    #[test]
    fn no_range_is_shown_until_there_is_something_to_show() {
        let mut app = loaded(&["a.mp4"]);
        let entity = app.entity_named("a.mp4");
        let _ = app.update(Message::RowToggled(entity));

        assert_eq!(app.sequence_range(), None, "not a series yet");

        let _ = app.update(Message::SeriesSet(true));
        assert_eq!(app.sequence_range(), None, "no numbers typed yet");
    }

    #[test]
    fn update_is_blocked_until_the_sequence_is_fully_described() {
        let mut app = loaded(&["a.mp4"]);
        let entity = app.entity_named("a.mp4");
        let _ = app.update(Message::RowToggled(entity));
        let _ = app.update(Message::SeriesSet(true));

        assert!(!update_is_enabled(&app));
        assert_eq!(app.blocking_problem(), Some(fl!("needs-title")));

        let _ = app.update(Message::TitleChanged("Firefly".to_owned()));
        assert!(!update_is_enabled(&app));
        assert_eq!(app.blocking_problem(), Some(fl!("needs-numbers")));

        let _ = app.update(Message::SeasonChanged("1".to_owned()));
        let _ = app.update(Message::EpisodeChanged("1".to_owned()));

        assert_eq!(app.blocking_problem(), None);
        assert!(update_is_enabled(&app));
    }

    #[test]
    fn update_is_blocked_while_renaming_has_no_usable_title() {
        let mut app = loaded(&["a.mp4"]);
        let entity = app.entity_named("a.mp4");
        let _ = app.update(Message::RowToggled(entity));
        let _ = app.update(Message::RenameSet(true));
        // The default film pattern wants a year; this test is about titles.
        let _ = app.update(Message::YearChanged("2005".to_owned()));

        assert_eq!(app.blocking_problem(), Some(fl!("needs-title")));

        let _ = app.update(Message::TitleChanged("///".to_owned()));
        assert_eq!(app.blocking_problem(), Some(fl!("title-unusable")));
        assert!(!update_is_enabled(&app));

        let _ = app.update(Message::TitleChanged("Serenity".to_owned()));
        assert_eq!(app.blocking_problem(), None);
        assert!(update_is_enabled(&app));
    }

    #[test]
    fn update_is_blocked_until_a_year_the_pattern_asks_for_is_typed() {
        let mut app = loaded(&["a.mp4"]);
        let entity = app.entity_named("a.mp4");
        let _ = app.update(Message::RowToggled(entity));
        let _ = app.update(Message::PatternChanged(
            PatternField::MovieFile,
            "%Title% (%Year%).%FileExtension%".to_owned(),
        ));
        let _ = app.update(Message::RenameSet(true));
        let _ = app.update(Message::TitleChanged("Serenity".to_owned()));

        assert!(app.year_is_required());
        assert_eq!(app.blocking_problem(), Some(fl!("needs-year")));
        assert!(!update_is_enabled(&app));

        let _ = app.update(Message::YearChanged("2005".to_owned()));

        assert!(!app.year_is_required());
        assert_eq!(app.blocking_problem(), None);
        assert!(update_is_enabled(&app));
    }

    #[test]
    fn a_pattern_that_never_mentions_a_year_does_not_demand_one() {
        let mut app = loaded(&["a.mp4"]);
        let entity = app.entity_named("a.mp4");
        let _ = app.update(Message::RowToggled(entity));
        let _ = app.update(Message::PatternChanged(
            PatternField::MovieFile,
            "%Title%.%FileExtension%".to_owned(),
        ));
        let _ = app.update(Message::RenameSet(true));
        let _ = app.update(Message::TitleChanged("Serenity".to_owned()));

        // Naming by title alone was the old default and is still a choice.
        assert!(!app.year_is_required());
        assert!(update_is_enabled(&app));
    }

    #[test]
    fn a_title_pattern_asking_for_a_year_needs_one_even_without_renaming() {
        let mut app = loaded(&["a.mp4"]);
        let entity = app.entity_named("a.mp4");
        let _ = app.update(Message::RowToggled(entity));
        let _ = app.update(Message::PatternChanged(
            PatternField::MovieTitle,
            "%Title% (%Year%)".to_owned(),
        ));

        // Nothing is composed from the pattern until there is a title, so an
        // untouched title field asks for nothing.
        assert!(!app.year_is_required());

        let _ = app.update(Message::TitleChanged("Serenity".to_owned()));
        assert!(app.year_is_required());
        assert!(!update_is_enabled(&app));

        let _ = app.update(Message::YearChanged("2005".to_owned()));
        assert!(!app.year_is_required());
    }

    #[test]
    fn a_half_typed_year_is_reported_by_its_field_and_not_twice() {
        let mut app = loaded(&["a.mp4"]);
        let entity = app.entity_named("a.mp4");
        let _ = app.update(Message::RowToggled(entity));
        let _ = app.update(Message::PatternChanged(
            PatternField::MovieFile,
            "%Title% (%Year%).%FileExtension%".to_owned(),
        ));
        let _ = app.update(Message::RenameSet(true));
        let _ = app.update(Message::TitleChanged("Serenity".to_owned()));
        let _ = app.update(Message::YearChanged("19".to_owned()));

        // The field shows its own range error; saying "enter a year" beneath
        // it as well would just be the same complaint in weaker words.
        assert!(app.edit.year_is_invalid());
        assert!(!app.year_is_required());
        assert_eq!(app.blocking_problem(), None);
        assert!(!update_is_enabled(&app));
    }

    /// A model with one ticked file, a title, and a pattern that wants an
    /// identifier — the state every provider rule below is judged in.
    fn ready_for_an_identifier(files: &[&str]) -> AppModel {
        let mut app = loaded(files);
        for name in files {
            let entity = app.entity_named(name);
            let _ = app.update(Message::RowToggled(entity));
        }
        let _ = app.update(Message::PatternChanged(
            PatternField::MovieFile,
            "%Title% (%Year%) [%ProviderId%].%FileExtension%".to_owned(),
        ));
        let _ = app.update(Message::RenameSet(true));
        let _ = app.update(Message::TitleChanged("Serenity".to_owned()));
        let _ = app.update(Message::YearChanged("2005".to_owned()));
        app
    }

    #[test]
    fn the_provider_fields_land_in_the_editor() {
        let mut app = AppModel::for_test();

        let _ = app.update(Message::ProviderSelected(Provider::Imdb.index()));
        let _ = app.update(Message::ProviderIdChanged("tt0379786".to_owned()));

        assert_eq!(app.edit.provider, Provider::Imdb);
        assert_eq!(app.edit.provider_tag().as_deref(), Some("imdbid-tt0379786"));
    }

    #[test]
    fn update_is_blocked_until_an_identifier_the_pattern_asks_for_is_typed() {
        let mut app = ready_for_an_identifier(&["a.mp4"]);

        assert!(app.provider_id_is_required());
        assert_eq!(app.blocking_problem(), Some(fl!("needs-provider-id")));
        assert!(!update_is_enabled(&app));

        let _ = app.update(Message::ProviderIdChanged("16320".to_owned()));

        assert!(!app.provider_id_is_required());
        assert_eq!(app.blocking_problem(), None);
        assert!(update_is_enabled(&app));
    }

    #[test]
    fn a_malformed_identifier_is_left_to_its_own_field_to_report() {
        let mut app = ready_for_an_identifier(&["a.mp4"]);
        let _ = app.update(Message::ProviderIdChanged("tt0379786".to_owned()));

        assert!(app.edit.provider_id_is_invalid());
        assert!(
            !app.provider_id_is_required(),
            "the field says what is wrong; the panel must not say it again"
        );
        assert_eq!(app.blocking_problem(), None);
        assert!(!update_is_enabled(&app), "but it still cannot be written");
    }

    #[test]
    fn one_identifier_refuses_to_be_stamped_onto_a_whole_selection() {
        // An identifier names a single title. Broadcasting it the way the
        // title and year are broadcast would point every file at one entry.
        let mut app = ready_for_an_identifier(&["a.mp4", "b.mkv"]);
        let _ = app.update(Message::ProviderIdChanged("16320".to_owned()));

        assert!(app.provider_id_is_ambiguous());
        assert_eq!(app.blocking_problem(), Some(fl!("provider-id-one-file")));
        assert!(!update_is_enabled(&app));
    }

    #[test]
    fn a_second_file_is_fine_once_the_pattern_stops_asking() {
        let mut app = ready_for_an_identifier(&["a.mp4", "b.mkv"]);
        let _ = app.update(Message::ProviderIdChanged("16320".to_owned()));
        assert!(!update_is_enabled(&app));

        // The identifier is still typed; it simply reaches nothing now.
        let _ = app.update(Message::PatternChanged(
            PatternField::MovieFile,
            "%Title% (%Year%).%FileExtension%".to_owned(),
        ));

        assert!(!app.provider_id_is_ambiguous());
        assert_eq!(app.blocking_problem(), None);
        assert!(update_is_enabled(&app));
    }

    #[test]
    fn an_unticked_file_does_not_make_an_identifier_ambiguous() {
        // Two files in the library, one ticked: the count that matters is the
        // ticked one, and `editable_checked` is what reports it.
        let mut app = ready_for_an_identifier(&["a.mp4"]);
        let _ = app.update(Message::ProviderIdChanged("16320".to_owned()));

        assert_eq!(app.editable_checked(), 1);
        assert!(!app.provider_id_is_ambiguous());
        assert!(update_is_enabled(&app));
    }

    #[test]
    fn update_is_blocked_when_the_sequence_would_run_off_the_end() {
        let mut app = loaded(&["a.mp4", "b.mkv", "c.mkv"]);
        for name in ["a.mp4", "b.mkv", "c.mkv"] {
            let entity = app.entity_named(name);
            let _ = app.update(Message::RowToggled(entity));
        }

        let _ = app.update(Message::TitleChanged("Firefly".to_owned()));
        let _ = app.update(Message::SeriesSet(true));
        let _ = app.update(Message::SeasonChanged("1".to_owned()));
        let _ = app.update(Message::EpisodeChanged("998".to_owned()));

        assert_eq!(
            app.blocking_problem(),
            Some(fl!("sequence-too-long", max = naming::MAX_NUMBER))
        );
        assert!(!update_is_enabled(&app));
    }

    #[test]
    fn the_editor_builds_with_the_naming_controls_open() {
        let mut app = loaded(&["a.mp4", "b.mkv"]);
        for name in ["a.mp4", "b.mkv"] {
            let entity = app.entity_named(name);
            let _ = app.update(Message::RowToggled(entity));
        }

        let _ = app.update(Message::TitleChanged("Firefly".to_owned()));
        let _ = app.update(Message::SeriesSet(true));
        let _ = app.update(Message::SeasonChanged("1".to_owned()));
        let _ = app.update(Message::EpisodeChanged("1".to_owned()));
        let _ = app.update(Message::RenameSet(true));

        // Builds the panel in the state with every optional row on screen.
        let _ = app.editor_panel();
        let _ = app.naming_controls();
        let _ = app.view();
    }

    #[test]
    fn a_sequenced_plan_previews_each_file_s_own_title_and_name() {
        let scratch = MetaScratch::new("app-sequence-preview");
        let mut app = ready_to_write(&scratch, &["sample.mkv", "sample.mp4"]);
        app.edit.set_title("Firefly");
        app.edit.set_sequence_as_series(true);
        app.edit.set_season("1");
        app.edit.set_episode("1");
        app.edit.set_rename_files(true);

        let changes = plan_for(&app);
        let _ = app.update(Message::PlanPrepared(changes));

        let Some(Modal::Confirm(listed)) = app.modal.as_ref() else {
            panic!("expected a confirmation, got {:?}", app.modal);
        };
        assert_eq!(listed.len(), 2);

        let titles: Vec<&str> = listed
            .iter()
            .filter_map(|change| change.new_title.as_deref())
            .collect();
        assert_eq!(titles, ["Firefly - S01 - E01", "Firefly - S01 - E02"]);

        let names: Vec<&str> = listed.iter().filter_map(PlannedChange::new_name).collect();
        assert_eq!(
            names,
            ["Firefly - S01 - E01.mkv", "Firefly - S01 - E02.mp4"]
        );

        // The dialog has to render the renames it is promising.
        assert!(app.dialog().is_some());
    }

    #[test]
    fn confirming_a_sequenced_rename_retags_and_moves_every_file() {
        let scratch = MetaScratch::new("app-sequence-write");
        let mut app = ready_to_write(&scratch, &["sample.mkv", "sample.mp4"]);
        app.edit.set_title("Firefly");
        app.edit.set_sequence_as_series(true);
        app.edit.set_season("1");
        app.edit.set_episode("1");
        app.edit.set_rename_files(true);

        let changes = plan_for(&app);
        let _ = app.update(Message::PlanPrepared(changes.clone()));
        let _ = app.update(Message::ConfirmUpdate);
        assert_eq!(app.modal, Some(Modal::Writing));

        let outcomes = metadata::apply(&changes, &app.edit);
        let _ = app.update(Message::WriteFinished(Box::new(metadata::summarize(
            &outcomes,
        ))));

        let Some(Modal::Report(report)) = app.modal.as_ref() else {
            panic!("expected a report, got {:?}", app.modal);
        };
        assert_eq!(report.written, 2);
        assert!(report.is_clean());

        let first = scratch.path("Firefly - S01 - E01.mkv");
        let second = scratch.path("Firefly - S01 - E02.mp4");
        assert!(first.is_file(), "the first episode should be renamed");
        assert!(second.is_file(), "the second episode should be renamed");
        assert_eq!(
            metadata::read(&first).expect("read back").title.as_deref(),
            Some("Firefly - S01 - E01")
        );
    }

    #[test]
    fn a_refused_rename_is_reported_in_the_confirmation() {
        let scratch = MetaScratch::new("app-rename-clash");
        // Both MP4s, so both want `Blade Runner (1982).mp4`. An MKV and an MP4
        // of the same film would not clash: the extension keeps them apart.
        let mut app = ready_to_write(&scratch, &["sample.mp4", "silent.mp4"]);
        app.edit.set_title("Blade Runner");
        app.edit.set_rename_files(true);

        // Not sequencing, so both files want the one name.
        let changes = plan_for(&app);
        let _ = app.update(Message::PlanPrepared(changes));

        let Some(Modal::Confirm(listed)) = app.modal.as_ref() else {
            panic!("expected a confirmation, got {:?}", app.modal);
        };
        assert!(listed.iter().all(|change| !change.is_writable()));

        // The dialog must render the refusals, and offer no way to write.
        assert!(app.dialog().is_some());

        let _ = app.update(Message::ConfirmUpdate);
        assert_eq!(app.modal, None, "nothing writable means nothing to write");
    }

    #[test]
    fn every_name_problem_has_a_sentence_of_its_own() {
        for problem in [
            NameProblem::Unusable("x.mkv".to_owned()),
            NameProblem::Duplicate("x.mkv".to_owned()),
            NameProblem::Taken("x.mkv".to_owned()),
        ] {
            let text = name_problem_text("source.mkv", &problem);

            assert!(text.contains("source.mkv"), "{text}");
            assert!(text.contains("x.mkv"), "{text}");
        }
    }

    // ---------- the settings page ----------

    #[test]
    fn the_settings_page_opens_from_the_header_bar() {
        let mut app = AppModel::for_test();
        let _ = app.update(Message::ToggleContextPage(ContextPage::Settings));

        assert_eq!(app.context_page, ContextPage::Settings);
        assert!(app.core.window.show_context);
        assert!(app.context_drawer().is_some());

        // Asking again closes it.
        let _ = app.update(Message::ToggleContextPage(ContextPage::Settings));
        assert!(!app.core.window.show_context);
    }

    #[test]
    fn editing_a_pattern_stores_it_and_reaches_the_plan() {
        let mut app = AppModel::for_test();

        let _ = app.update(Message::PatternChanged(
            PatternField::EpisodeFile,
            "S%Season%E%Episode%.%FileExtension%".to_owned(),
        ));

        assert_eq!(
            app.config.episode_file_pattern,
            "S%Season%E%Episode%.%FileExtension%"
        );
        assert_eq!(
            app.patterns().file_pattern(true),
            "S%Season%E%Episode%.%FileExtension%"
        );
        assert!(app.patterns_are_customized());
    }

    #[test]
    fn a_custom_pattern_is_what_the_preview_uses() {
        let scratch = MetaScratch::new("app-custom-pattern");
        let mut app = ready_to_write(&scratch, &["sample.mkv"]);
        app.edit.set_title("Firefly");
        app.edit.set_sequence_as_series(true);
        app.edit.set_season("1");
        app.edit.set_episode("4");
        app.edit.set_rename_files(true);
        let _ = app.update(Message::PatternChanged(
            PatternField::EpisodeFile,
            "S%Season%E%Episode% - %Title%.%FileExtension%".to_owned(),
        ));

        let changes = plan_for(&app);

        assert_eq!(changes[0].new_name(), Some("S01E04 - Firefly.mkv"));
    }

    #[test]
    fn the_shipped_film_name_carries_the_year_for_jellyfin() {
        let scratch = MetaScratch::new("app-year-in-name");
        let mut app = ready_to_write(&scratch, &["sample.mkv"]);
        app.edit.set_title("Serenity");
        app.edit.set_year("2005");
        app.edit.set_rename_files(true);

        // No pattern is set here on purpose: this is what a fresh install does.
        assert!(!app.patterns_are_customized());

        let changes = plan_for(&app);

        assert_eq!(changes[0].new_name(), Some("Serenity (2005).mkv"));
        // The tag keeps the title alone; only the file name carries the year.
        assert_eq!(changes[0].new_title.as_deref(), Some("Serenity"));
    }

    #[test]
    fn an_identifier_reaches_the_name_jellyfin_will_read() {
        let scratch = MetaScratch::new("app-provider-id");
        let mut app = ready_to_write(&scratch, &["sample.mkv"]);
        app.edit.set_title("Serenity");
        app.edit.set_year("2005");
        app.edit.set_provider_id("16320");
        app.edit.set_rename_files(true);
        let _ = app.update(Message::PatternChanged(
            PatternField::MovieFile,
            "%Title% (%Year%) [%ProviderId%].%FileExtension%".to_owned(),
        ));

        let changes = plan_for(&app);

        assert_eq!(
            changes[0].new_name(),
            Some("Serenity (2005) [tmdbid-16320].mkv")
        );
        // The tag is unaffected: an identifier is for the file name only.
        assert_eq!(changes[0].new_title.as_deref(), Some("Serenity"));
    }

    #[test]
    fn a_renamed_file_with_an_identifier_actually_moves() {
        let scratch = MetaScratch::new("app-provider-write");
        let mut app = ready_to_write(&scratch, &["sample.mkv"]);
        app.edit.set_title("Serenity");
        app.edit.set_year("2005");
        app.edit.set_provider_index(Provider::Imdb.index());
        app.edit.set_provider_id("tt0379786");
        app.edit.set_rename_files(true);
        let _ = app.update(Message::PatternChanged(
            PatternField::MovieFile,
            "%Title% (%Year%) [%ProviderId%].%FileExtension%".to_owned(),
        ));

        let changes = plan_for(&app);
        let outcomes = metadata::apply(&changes, &app.edit);

        assert_eq!(outcomes[0].result, Ok(()));
        assert!(
            scratch
                .path("Serenity (2005) [imdbid-tt0379786].mkv")
                .is_file()
        );
    }

    // ---------- sidecars ----------

    #[test]
    fn the_sidecar_fields_land_in_the_editor() {
        let mut app = AppModel::for_test();

        let _ = app.update(Message::NfoSet(true));
        let _ = app.update(Message::PlotChanged("A crew take a passenger.".to_owned()));
        let _ = app.update(Message::SortTitleChanged("Serenity".to_owned()));

        assert!(app.edit.write_nfo);
        assert_eq!(app.edit.plot(), Some("A crew take a passenger."));
        assert_eq!(app.edit.sort_title(), Some("Serenity"));

        let _ = app.update(Message::NfoSet(false));
        assert!(!app.edit.write_nfo);
    }

    #[test]
    fn the_sidecar_switch_alone_is_enough_to_enable_a_write() {
        // Nothing is being written into the container, but a sidecar is still
        // a change worth making.
        let mut app = loaded(&["a.mp4"]);
        let entity = app.entity_named("a.mp4");
        let _ = app.update(Message::RowToggled(entity));

        assert!(!update_is_enabled(&app), "nothing asked for yet");

        let _ = app.update(Message::NfoSet(true));
        let _ = app.update(Message::PlotChanged("A plot.".to_owned()));

        assert!(!app.edit.is_empty());
        assert_eq!(app.blocking_problem(), None);
        assert!(update_is_enabled(&app));
    }

    #[test]
    fn the_confirmation_names_the_sidecar_it_will_write() {
        let scratch = MetaScratch::new("app-nfo-confirm");
        let mut app = ready_to_write(&scratch, &["sample.mkv"]);
        app.edit.set_write_nfo(true);
        app.edit.set_plot("A blade runner hunts replicants.");

        let changes = plan_for(&app);
        let _ = app.update(Message::PlanPrepared(changes));

        let Some(Modal::Confirm(listed)) = app.modal.as_ref() else {
            panic!("expected a confirmation, got {:?}", app.modal);
        };
        assert_eq!(listed[0].nfo_name().as_deref(), Some("sample.nfo"));

        // The dialog has to render the sidecar it is promising.
        assert!(app.dialog().is_some());
    }

    #[test]
    fn a_refused_sidecar_is_explained_in_the_confirmation() {
        let scratch = MetaScratch::new("app-nfo-refused");
        let mut app = ready_to_write(&scratch, &["sample.mkv"]);
        app.edit.set_write_nfo(true);
        app.edit.set_plot("A plot.");

        std::fs::write(
            scratch.path("sample.nfo"),
            b"<movie><plot>mine</plot></movie>",
        )
        .expect("occupy the sidecar name");
        // A file the application did not write this run is not its to replace,
        // and `plan` only treats its own previous sidecar as replaceable.
        std::fs::write(scratch.path("decoy.mkv"), b"").expect("a decoy");

        let changes = metadata::plan(&[scratch.path("decoy.mkv")], &app.edit, &app.patterns());
        let _ = app.update(Message::PlanPrepared(changes));

        assert!(app.dialog().is_some(), "the refusal must be rendered");

        let _ = app.update(Message::ConfirmUpdate);
        assert_eq!(app.modal, None, "nothing writable means nothing to write");
    }

    #[test]
    fn every_sidecar_problem_has_a_sentence_of_its_own() {
        for problem in [
            nfo::Problem::Duplicate("x.nfo".to_owned()),
            nfo::Problem::Exists("x.nfo".to_owned()),
        ] {
            let text = nfo_problem_text("source.mkv", &problem);

            assert!(text.contains("source.mkv"), "{text}");
            assert!(text.contains("x.nfo"), "{text}");
        }

        let text = nfo_problem_text("source.mkv", &nfo::Problem::Unusable);
        assert!(text.contains("source.mkv"), "{text}");
    }

    #[test]
    fn a_sidecar_is_written_beside_the_file_through_the_whole_flow() {
        let scratch = MetaScratch::new("app-nfo-write");
        let mut app = ready_to_write(&scratch, &["sample.mkv"]);
        app.edit.set_write_nfo(true);
        app.edit.set_plot("A blade runner hunts replicants.");
        app.edit.set_provider_id("78");

        let changes = plan_for(&app);
        let _ = app.update(Message::PlanPrepared(changes.clone()));
        let _ = app.update(Message::ConfirmUpdate);

        let outcomes = metadata::apply(&changes, &app.edit);
        let _ = app.update(Message::WriteFinished(Box::new(metadata::summarize(
            &outcomes,
        ))));

        let Some(Modal::Report(report)) = app.modal.as_ref() else {
            panic!("expected a report, got {:?}", app.modal);
        };
        assert!(report.is_clean(), "{report:?}");

        let written =
            std::fs::read_to_string(scratch.path("sample.nfo")).expect("the sidecar should exist");
        assert!(
            written.contains("<uniqueid type=\"tmdb\">78</uniqueid>"),
            "{written}"
        );
    }

    #[test]
    fn the_editor_builds_with_the_sidecar_fields_on_screen() {
        let mut app = loaded(&["a.mp4"]);
        let entity = app.entity_named("a.mp4");
        let _ = app.update(Message::RowToggled(entity));
        let _ = app.update(Message::NfoSet(true));
        let _ = app.update(Message::PlotChanged("A plot.".to_owned()));
        let _ = app.update(Message::SortTitleChanged("Sorted".to_owned()));
        let _ = app.update(Message::ProviderIdChanged("16320".to_owned()));

        // Builds the panel with every optional sidecar row showing.
        let _ = app.editor_panel();
        let _ = app.naming_controls();
        render(&app);
    }

    #[test]
    fn restoring_the_defaults_undoes_every_edited_pattern() {
        let mut app = AppModel::for_test();

        for field in PatternField::ALL {
            let _ = app.update(Message::PatternChanged(field, "%Title%".to_owned()));
        }
        assert!(app.patterns_are_customized());

        let _ = app.update(Message::PatternsReset);

        assert!(!app.patterns_are_customized());
        assert_eq!(app.patterns(), Patterns::default());
    }

    #[test]
    fn a_pattern_left_untouched_is_not_counted_as_customized() {
        let app = AppModel::for_test();

        assert!(!app.patterns_are_customized());
        assert_eq!(app.patterns(), Patterns::default());
    }

    #[test]
    fn the_settings_page_builds_in_both_states() {
        let mut app = AppModel::for_test();

        // With defaults, the reset button is disabled; with an edit, enabled.
        let _ = app.settings_page();

        let _ = app.update(Message::PatternChanged(
            PatternField::MovieFile,
            "%Title%.%FileExtension%.bak".to_owned(),
        ));
        let _ = app.settings_page();
    }

    #[test]
    fn every_pattern_field_reads_and_writes_its_own_slot() {
        // Guards against two variants pointing at the same config field.
        let mut config = Config::default();

        for (index, field) in PatternField::ALL.iter().enumerate() {
            field.set(&mut config, format!("pattern {index}"));
        }

        for (index, field) in PatternField::ALL.iter().enumerate() {
            assert_eq!(field.get(&config), format!("pattern {index}"));
            assert_ne!(field.label(), "");
            assert_ne!(field.default_pattern(), "");
        }
    }

    // ---------- the library keeps up with a rename ----------

    #[test]
    fn a_rename_updates_the_row_and_keeps_its_tick() {
        let scratch = MetaScratch::new("app-rename-refresh");
        let mut app = ready_to_write(&scratch, &["sample.mkv"]);
        app.edit.set_rename_files(true);

        let before = app.checked_paths().remove(0);
        app.scan_root = before.parent().map(std::path::Path::to_path_buf);
        let changes = plan_for(&app);
        let outcomes = metadata::apply(&changes, &app.edit);
        let report = metadata::summarize(&outcomes);
        assert_eq!(report.renamed.len(), 1, "the file should have moved");

        let after = report.renamed[0].1.clone();
        let _ = app.update(Message::WriteFinished(Box::new(report)));

        // The grid must not still be showing a name that no longer exists.
        let names: Vec<&str> = app
            .files
            .iter()
            .map(|file| file.file_name.as_str())
            .collect();
        assert_eq!(names, ["Blade Runner (1982).mkv"]);

        // And the tick must have followed the file, not been left on a path
        // that is now gone.
        assert!(!app.checked.contains(&before), "the old path is stale");
        assert!(app.checked.contains(&after), "the tick should have moved");

        // The tick box is the row's own flag, so the rebuilt row has to carry
        // it or the grid would show the file as untouched.
        let entity = app.entity_named("Blade Runner (1982).mkv");
        let row = app.table.item(entity).expect("the renamed row");
        assert!(row.checked, "the row should still look ticked");
    }

    #[test]
    fn a_rename_is_adopted_even_with_no_folder_to_rescan() {
        // `adopt_renames` has to stand on its own: the rescan is a correction,
        // not the thing that makes the grid right.
        let mut app = loaded(&["raw_t00.mkv"]);
        let before = app.entity_named("raw_t00.mkv");
        let _ = app.update(Message::RowToggled(before));
        let old = PathBuf::from(ROOT).join("raw_t00.mkv");
        let new = PathBuf::from(ROOT).join("Firefly - S01 - E01.mkv");

        app.adopt_renames(&[(old.clone(), new.clone())]);

        assert_eq!(app.files[0].file_name, "Firefly - S01 - E01.mkv");
        assert_eq!(app.files[0].path, new);
        assert!(!app.checked.contains(&old));
        assert!(app.checked.contains(&new));
    }

    #[test]
    fn adopting_nothing_leaves_the_library_alone() {
        let mut app = loaded(&["a.mp4"]);
        let before = app.files.clone();

        app.adopt_renames(&[]);

        assert_eq!(app.files, before);
    }

    #[test]
    fn a_rename_of_a_file_that_was_not_ticked_moves_no_tick() {
        let mut app = loaded(&["a.mp4", "b.mkv"]);
        let entity = app.entity_named("a.mp4");
        let _ = app.update(Message::RowToggled(entity));

        let old = PathBuf::from(ROOT).join("b.mkv");
        let new = PathBuf::from(ROOT).join("Renamed.mkv");
        app.adopt_renames(&[(old, new.clone())]);

        assert!(
            !app.checked.contains(&new),
            "an unticked file stays unticked"
        );
        assert_eq!(app.checked.len(), 1);
    }

    #[test]
    fn a_finished_write_rescans_so_the_grid_matches_the_disk() {
        let mut app = loaded(&["a.mp4"]);
        let report = WriteReport {
            written: 1,
            ..WriteReport::default()
        };

        let _ = app.update(Message::WriteFinished(Box::new(report)));

        // A write changes modification times even when nothing is renamed, so
        // the grid is only honest after another look at the folder.
        assert!(app.scanning, "a write should trigger a rescan");
        assert!(matches!(app.modal, Some(Modal::Report(_))));
    }

    #[test]
    fn a_write_that_changed_nothing_does_not_rescan() {
        let mut app = loaded(&["a.mp4"]);

        let _ = app.update(Message::WriteFinished(Box::default()));

        assert!(!app.scanning, "there is nothing to look at again");
        assert!(matches!(app.modal, Some(Modal::Report(_))));
    }

    #[test]
    fn the_header_bar_leads_with_the_application_icon() {
        use cosmic::Application as _;

        let app = AppModel::for_test();
        let start = app.header_start();

        // The icon first, then the menu bar: `header_bar` lays these out from
        // the left, so the order here is the order on screen.
        assert_eq!(
            start.len(),
            2,
            "expected the app icon followed by the menu bar"
        );
    }
}
