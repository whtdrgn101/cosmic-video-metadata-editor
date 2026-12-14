// SPDX-License-Identifier: MPL-2.0

//! Persisted application configuration, managed by `cosmic-config`.

use crate::media::naming::{self, Patterns};
use cosmic::cosmic_config::{self, CosmicConfigEntry, cosmic_config_derive::CosmicConfigEntry};
use std::path::{Path, PathBuf};

/// File extensions scanned for by default, without the leading dot.
pub const DEFAULT_MEDIA_EXTENSIONS: &[&str] = &["mp4", "mkv", "m4v", "avi", "mov", "webm", "ts"];

/// Configuration data that persists between application runs.
#[derive(Debug, Clone, CosmicConfigEntry, Eq, PartialEq)]
#[version = 1]
pub struct Config {
    /// The last directory the user scanned, restored on the next launch.
    pub last_directory: Option<PathBuf>,
    /// Whether a scan descends into subdirectories (e.g. `Season 01/`).
    pub scan_recursive: bool,
    /// Extensions (no leading dot, lowercase) treated as video files.
    pub media_extensions: Vec<String>,

    /// Pattern for the metadata title of a film.
    ///
    /// The four patterns are stored as separate fields rather than as one
    /// struct so that `cosmic-config` keeps each in its own file: a user who
    /// hand-edits one and gets it wrong loses only that one to its default.
    pub movie_title_pattern: String,
    /// Pattern for the metadata title of an episode.
    pub episode_title_pattern: String,
    /// Pattern for the file name of a film.
    pub movie_file_pattern: String,
    /// Pattern for the file name of an episode.
    pub episode_file_pattern: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            last_directory: None,
            scan_recursive: true,
            media_extensions: DEFAULT_MEDIA_EXTENSIONS
                .iter()
                .map(|ext| (*ext).to_string())
                .collect(),
            movie_title_pattern: naming::DEFAULT_MOVIE_TITLE.to_owned(),
            episode_title_pattern: naming::DEFAULT_EPISODE_TITLE.to_owned(),
            movie_file_pattern: naming::DEFAULT_MOVIE_FILE.to_owned(),
            episode_file_pattern: naming::DEFAULT_EPISODE_FILE.to_owned(),
        }
    }
}

impl Config {
    /// Opens the configuration handler for this application.
    ///
    /// Returns `None` when `cosmic-config` is unavailable, in which case the
    /// application runs with defaults and does not persist changes.
    pub fn handler(app_id: &str) -> Option<cosmic_config::Config> {
        match cosmic_config::Config::new(app_id, Self::VERSION) {
            Ok(handler) => Some(handler),
            Err(why) => {
                eprintln!("failed to open config handler: {why}");
                None
            }
        }
    }

    /// Loads the stored configuration, falling back to defaults per-field.
    pub fn load(handler: Option<&cosmic_config::Config>) -> Self {
        let Some(handler) = handler else {
            return Self::default();
        };

        match Self::get_entry(handler) {
            Ok(config) => config,
            Err((errors, config)) => {
                for why in errors {
                    eprintln!("error loading app config: {why}");
                }
                config
            }
        }
    }

    /// The naming patterns in force.
    ///
    /// A pattern that has been emptied falls back to its default, because a
    /// blank pattern would name every file the same thing.
    #[must_use]
    pub fn patterns(&self) -> Patterns {
        let or_default = |stored: &String, fallback: &str| {
            let trimmed = stored.trim();

            if trimmed.is_empty() {
                fallback.to_owned()
            } else {
                trimmed.to_owned()
            }
        };

        Patterns {
            movie_title: or_default(&self.movie_title_pattern, naming::DEFAULT_MOVIE_TITLE),
            episode_title: or_default(&self.episode_title_pattern, naming::DEFAULT_EPISODE_TITLE),
            movie_file: or_default(&self.movie_file_pattern, naming::DEFAULT_MOVIE_FILE),
            episode_file: or_default(&self.episode_file_pattern, naming::DEFAULT_EPISODE_FILE),
        }
    }

    /// Returns `true` when `path` has one of the configured media extensions.
    #[must_use]
    pub fn is_media_file(&self, path: &Path) -> bool {
        let Some(extension) = path.extension().and_then(|ext| ext.to_str()) else {
            return false;
        };

        // Tolerate a leading dot in a hand-edited config value.
        self.media_extensions.iter().any(|allowed| {
            allowed
                .trim_start_matches('.')
                .eq_ignore_ascii_case(extension)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A config handler rooted in a throwaway directory, so tests never touch
    /// the developer's real `cosmic-config` store. Returns the handler and the
    /// directory to remove afterwards.
    fn scratch_handler(name: &str) -> (cosmic_config::Config, PathBuf) {
        let dir = std::env::temp_dir().join(format!("vme-config-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let handler = cosmic_config::Config::with_custom_path(
            "io.github.whtdrgn101.cosmic-video-metadata-editor-test",
            Config::VERSION,
            dir.clone(),
        )
        .unwrap();

        (handler, dir)
    }

    #[test]
    fn the_default_scans_recursively_for_the_usual_containers() {
        let config = Config::default();

        assert!(config.scan_recursive);
        assert_eq!(config.last_directory, None);
        assert!(config.media_extensions.iter().any(|ext| ext == "mkv"));
        assert!(config.media_extensions.iter().any(|ext| ext == "mp4"));
        assert_eq!(
            config.media_extensions.len(),
            DEFAULT_MEDIA_EXTENSIONS.len()
        );
    }

    #[test]
    fn extensions_match_regardless_of_case() {
        let config = Config::default();

        assert!(config.is_media_file(Path::new("/media/a.mkv")));
        assert!(config.is_media_file(Path::new("/media/a.MKV")));
        assert!(config.is_media_file(Path::new("/media/a.Mp4")));
    }

    #[test]
    fn files_with_an_unknown_or_missing_extension_are_not_media() {
        let config = Config::default();

        assert!(!config.is_media_file(Path::new("/media/notes.txt")));
        assert!(!config.is_media_file(Path::new("/media/README")));
        assert!(!config.is_media_file(Path::new("/media/")));
    }

    #[test]
    fn a_hand_edited_extension_may_keep_its_leading_dot() {
        let config = Config {
            media_extensions: vec![".mkv".to_string()],
            ..Config::default()
        };

        assert!(config.is_media_file(Path::new("/media/a.mkv")));
        assert!(!config.is_media_file(Path::new("/media/a.mp4")));
    }

    #[test]
    fn loading_without_a_handler_yields_the_defaults() {
        assert_eq!(Config::load(None), Config::default());
    }

    #[test]
    fn an_empty_store_yields_the_defaults() {
        let (handler, dir) = scratch_handler("empty");

        assert_eq!(Config::load(Some(&handler)), Config::default());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_written_config_is_read_back_unchanged() {
        let (handler, dir) = scratch_handler("roundtrip");

        let stored = Config {
            last_directory: Some(PathBuf::from("/media/tv")),
            scan_recursive: false,
            media_extensions: vec!["mkv".to_string(), "mp4".to_string()],
            episode_file_pattern: "S%Season%E%Episode%.%FileExtension%".to_string(),
            ..Config::default()
        };
        stored.write_entry(&handler).unwrap();

        assert_eq!(Config::load(Some(&handler)), stored);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_changed_key_is_reported_by_update_keys() {
        let (handler, dir) = scratch_handler("update-keys");

        let stored = Config {
            scan_recursive: false,
            ..Config::default()
        };
        stored.write_entry(&handler).unwrap();

        let mut config = Config::default();
        let (errors, changed) = config.update_keys(&handler, &["scan_recursive"]);

        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(changed, ["scan_recursive"]);
        assert!(!config.scan_recursive);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_handler_can_be_opened_for_an_application_id() {
        // Uses the real lookup path, but only reads: `cosmic-config` creates the
        // directory for the id and nothing else until a write.
        assert!(
            Config::handler("io.github.whtdrgn101.cosmic-video-metadata-editor-test").is_some()
        );
    }

    #[test]
    fn the_default_patterns_are_the_documented_ones() {
        let patterns = Config::default().patterns();

        assert_eq!(patterns, Patterns::default());
    }

    #[test]
    fn a_configured_pattern_reaches_the_naming_layer() {
        let config = Config {
            episode_file_pattern: "S%Season%E%Episode% - %Title%.%FileExtension%".to_string(),
            ..Config::default()
        };

        assert_eq!(
            config.patterns().file_pattern(true),
            "S%Season%E%Episode% - %Title%.%FileExtension%"
        );
        // The others are untouched.
        assert_eq!(
            config.patterns().file_pattern(false),
            naming::DEFAULT_MOVIE_FILE
        );
    }

    #[test]
    fn an_emptied_pattern_falls_back_rather_than_naming_every_file_alike() {
        let config = Config {
            movie_file_pattern: String::new(),
            episode_title_pattern: "   ".to_string(),
            ..Config::default()
        };

        assert_eq!(config.patterns().movie_file, naming::DEFAULT_MOVIE_FILE);
        assert_eq!(
            config.patterns().episode_title,
            naming::DEFAULT_EPISODE_TITLE
        );
    }

    #[test]
    fn a_pattern_is_trimmed_so_a_stray_space_cannot_pad_a_name() {
        let config = Config {
            movie_file_pattern: "  %Title%.%FileExtension%  ".to_string(),
            ..Config::default()
        };

        assert_eq!(config.patterns().movie_file, "%Title%.%FileExtension%");
    }
}
