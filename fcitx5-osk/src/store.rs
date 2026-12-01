use core::hash::Hash;
use std::{borrow::Cow, collections::HashMap, env, fmt::Display, path::PathBuf, rc::Rc};

use crate::{
    config::Config,
    custom_action::CustomAction,
    font,
    key_set::{Key, KeySet},
    layout::{KeyAreaLayout, KeyId},
    theme::Theme,
};

use anyhow::Result;
use figment::{
    Figment,
    providers::{Format, Toml},
};
use iced::{Font, Theme as IcedTheme};
use serde::Deserialize;

mod default_value;

pub const AUTO_LAYOUT: &str = "auto";

const BUILTIN_ICED_THEMES: [&str; 4] = ["Light", "Dark", "Tokyo Night Storm", "Tokyo Night Light"];

pub(crate) trait IdAndConfigPath {
    type IdType;

    fn id(&self) -> &Self::IdType;

    fn path(&self) -> Option<&PathBuf>;

    fn set_path<T: Into<PathBuf>>(&mut self, path: T);
}

pub struct Store {
    theme_names: Vec<String>,
    themes: HashMap<String, IcedTheme>,
    default_key_area_layouts: (Rc<KeyAreaLayout>, Rc<KeyAreaLayout>),
    key_area_layouts: HashMap<String, Rc<KeyAreaLayout>>,
    default_key_set: Rc<KeySet>,
    key_sets: HashMap<String, Rc<KeySet>>,
    custom_actions: HashMap<String, Rc<CustomAction>>,
    im_layout_mapping: HashMap<String, HashMap<String, String>>,
    im_font_mapping: HashMap<String, Font>,
}

impl Store {
    pub fn new() -> Self {
        let themes: HashMap<String, IcedTheme> = IcedTheme::ALL
            .iter()
            .filter(|t| BUILTIN_ICED_THEMES.iter().any(|bt| bt == &t.to_string()))
            .map(|t| (t.to_string(), t.clone()))
            .collect();
        let mut theme_names = themes.values().map(|t| t.to_string()).collect::<Vec<_>>();
        theme_names.sort_unstable();
        theme_names.insert(0, "Auto".to_string());
        let default_landscape_key_area_layout = Rc::new(
            init_default(default_value::DEFAULT_LANDSCAPE_KEY_AREA_LAYOUT_TOML)
                .expect("Unable to load default_landscape_key_area_layout"),
        );
        let default_portrait_key_area_layout = Rc::new(
            init_default(default_value::DEFAULT_PORTRAIT_KEY_AREA_LAYOUT_TOML)
                .expect("Unable to load default_portrait_key_area_layout"),
        );
        let default_key_set = Rc::new(
            init_default(default_value::DEFAULT_KEY_SET_TOML)
                .expect("Unable to load default_key_set"),
        );
        Self {
            theme_names,
            themes,
            default_key_area_layouts: (
                default_landscape_key_area_layout,
                default_portrait_key_area_layout,
            ),
            key_area_layouts: Default::default(),
            default_key_set,
            key_sets: Default::default(),
            custom_actions: Default::default(),
            im_layout_mapping: Default::default(),
            im_font_mapping: Default::default(),
        }
    }

    pub fn load(config: &Config) -> Result<Self> {
        let mut themes: HashMap<String, IcedTheme> = IcedTheme::ALL
            .iter()
            .filter(|t| BUILTIN_ICED_THEMES.iter().any(|bt| bt == &t.to_string()))
            .map(|t| (t.to_string(), t.clone()))
            .collect();
        init_confs::<_, Theme>(&xdg_config_folders_if_empty(
            config.theme_folders(),
            "themes",
        ))?
        .into_iter()
        .for_each(|(name, theme)| {
            themes.insert(name, theme.iced_theme().clone());
        });
        let mut theme_names = themes.values().map(|t| t.to_string()).collect::<Vec<_>>();
        theme_names.sort_unstable();
        theme_names.insert(0, "Auto".to_string());

        let default_landscape_key_area_layout = Rc::new(init_default(
            default_value::DEFAULT_LANDSCAPE_KEY_AREA_LAYOUT_TOML,
        )?);
        let default_portrait_key_area_layout = Rc::new(init_default(
            default_value::DEFAULT_PORTRAIT_KEY_AREA_LAYOUT_TOML,
        )?);
        let mut key_area_layouts = init_confs(&xdg_config_folders_if_empty(
            config.key_area_layout_folders(),
            "layouts",
        ))?;
        for (name, source) in [
            (
                "jis-landscape",
                include_str!("../../assets/layouts/jis-landscape.toml"),
            ),
            (
                "jis-portrait",
                include_str!("../../assets/layouts/jis-portrait.toml"),
            ),
            (
                "us-kana-landscape",
                include_str!("../../assets/layouts/us-kana-landscape.toml"),
            ),
            (
                "us-kana-portrait",
                include_str!("../../assets/layouts/us-kana-portrait.toml"),
            ),
        ] {
            if !key_area_layouts.contains_key(name) {
                key_area_layouts.insert(name.to_owned(), Rc::new(init_default(source)?));
            }
        }
        let default_key_set = Rc::new(init_default(default_value::DEFAULT_KEY_SET_TOML)?);
        let mut key_sets = init_confs(&xdg_config_folders_if_empty(
            config.key_set_folders(),
            "key_sets",
        ))?;
        for (name, source) in [
            ("jis", include_str!("../../assets/key_sets/jis.toml")),
            (
                "us-kana",
                include_str!("../../assets/key_sets/us-kana.toml"),
            ),
        ] {
            if !key_sets.contains_key(name) {
                key_sets.insert(name.to_owned(), Rc::new(init_default(source)?));
            }
        }
        let custom_actions = init_confs(&xdg_config_folders_if_empty(
            config.custom_action_folders(),
            "custom_actions",
        ))?;
        let im_layout_mapping = config.im_layout_mapping().clone();
        let im_font_mapping = config
            .im_font_mapping()
            .iter()
            .map(|(k, v)| (k.clone(), font::load(v)))
            .collect();
        Ok(Self {
            theme_names,
            themes,
            default_key_area_layouts: (
                default_landscape_key_area_layout,
                default_portrait_key_area_layout,
            ),
            key_area_layouts,
            default_key_set,
            key_sets,
            custom_actions,
            im_layout_mapping,
            im_font_mapping,
        })
    }

    pub fn theme_names(&self) -> &[String] {
        &self.theme_names
    }

    pub fn theme(&self, name: &str) -> Option<&IcedTheme> {
        self.themes.get(name)
    }

    fn default_key_area_layout(&self, portrait: bool) -> Rc<KeyAreaLayout> {
        if portrait {
            self.default_key_area_layouts.1.clone()
        } else {
            self.default_key_area_layouts.0.clone()
        }
    }

    fn key_area_layout(&self, name: &str) -> Option<Rc<KeyAreaLayout>> {
        self.key_area_layouts.get(name).cloned()
    }

    pub fn key(&self, key_id: &KeyId) -> Option<&Key> {
        let key_set = if let Some(key_set) = &key_id.key_set() {
            match self.key_sets.get(key_set) {
                Some(key_set) => key_set,
                None => {
                    tracing::warn!("key_set[{}] not found, default is used", key_set);
                    &self.default_key_set
                }
            }
        } else {
            &self.default_key_set
        };
        key_set.keys().get(key_id.key_name())
    }

    pub fn font_by_im(&self, im_name: &str) -> Font {
        self.im_font_mapping
            .get(im_name)
            .cloned()
            .unwrap_or_default()
    }

    pub fn resolve_layout(
        &self,
        im_name: &str,
        portrait: bool,
        choice: &str,
        detected: Option<&str>,
    ) -> Rc<KeyAreaLayout> {
        let mapping = if portrait {
            self.im_layout_mapping.get("portrait")
        } else {
            self.im_layout_mapping.get("landscape")
        };
        mapping
            .and_then(|m| m.get(im_name))
            .and_then(|layout_name| self.key_area_layout(layout_name))
            .or_else(|| {
                let name = if choice == AUTO_LAYOUT {
                    match (detected, portrait) {
                        (Some("jp"), false) => "jis-landscape",
                        (Some("jp"), true) => "jis-portrait",
                        _ => return None,
                    }
                } else if choice.is_empty() {
                    return None;
                } else {
                    choice
                };
                self.key_area_layout(name)
            })
            .unwrap_or_else(|| self.default_key_area_layout(portrait))
    }

    pub fn layout_choices(&self, portrait: bool) -> Vec<(String, String)> {
        let (jis, us_kana) = if portrait {
            ("jis-portrait", "us-kana-portrait")
        } else {
            ("jis-landscape", "us-kana-landscape")
        };
        let mut choices = vec![
            (AUTO_LAYOUT.to_owned(), "Auto".to_owned()),
            (String::new(), "English (US)".to_owned()),
            (jis.to_owned(), "Japanese (JIS)".to_owned()),
            (us_kana.to_owned(), "US with kana".to_owned()),
        ];
        let mut custom: Vec<_> = self
            .key_area_layouts
            .iter()
            .filter(|(name, layout)| {
                layout.path().is_some() && !choices.iter().any(|(id, _)| id == *name)
            })
            .map(|(name, _)| (name.clone(), name.clone()))
            .collect();
        custom.sort_unstable();
        choices.extend(custom);
        choices
    }

    pub fn layout_label(&self, id: &str) -> &str {
        match id {
            "default-landscape" | "default-portrait" => "English (US)",
            "jis-landscape" | "jis-portrait" => "Japanese (JIS)",
            "us-kana-landscape" | "us-kana-portrait" => "US with kana",
            _ => self
                .key_area_layouts
                .get(id)
                .map_or("English (US)", |layout| layout.name()),
        }
    }

    pub fn custom_action(&self, name: &str) -> Option<Rc<CustomAction>> {
        self.custom_actions.get(name).cloned()
    }

    pub fn custom_actions(&self) -> Vec<Rc<CustomAction>> {
        self.custom_actions.values().cloned().collect()
    }
}

fn xdg_config_folders_if_empty<'a>(dir_paths: &'a [PathBuf], sub_dir: &str) -> Cow<'a, [PathBuf]> {
    if dir_paths.is_empty() {
        let mut paths = vec![];
        if let Ok(config_dir_paths) = env::var("XDG_CONFIG_DIRS") {
            for path in config_dir_paths.split(":") {
                paths.push(path.trim().to_string());
            }
        }
        if let Ok(config_home_path) = env::var("XDG_CONFIG_HOME") {
            paths.push(config_home_path.trim().to_string());
        } else if let Ok(home_path) = env::var("HOME") {
            paths.push(format!("{home_path}/.config"));
        }

        paths
            .into_iter()
            .filter(|p| !p.is_empty())
            .map(|p| {
                let mut buf = PathBuf::from(p);
                buf.push("fcitx5-osk");
                buf.push(sub_dir);
                buf
            })
            .collect::<Vec<_>>()
            .into()
    } else {
        dir_paths.into()
    }
}

fn init_confs<'de, K, V>(dir_paths: &[PathBuf]) -> Result<HashMap<K, Rc<V>>>
where
    V: IdAndConfigPath<IdType = K> + Deserialize<'de>,
    K: Clone + Display + Eq + Hash,
{
    let mut m = HashMap::<K, Rc<V>>::new();
    for dir_path in dir_paths {
        if !dir_path.exists() {
            continue;
        }
        for file in dir_path.read_dir()? {
            let file = file?;
            let file_path = file.path();
            if let Some("toml") = file_path.extension().and_then(|p| p.to_str()) {
                let mut figment = Figment::new().merge(Toml::file(file_path));

                // Merge override files under .d
                let mut dot_d_path = file.path();
                if let Some(file_name) = dot_d_path.file_name().and_then(|n| n.to_str()) {
                    dot_d_path.set_file_name(format!("{file_name}.d"));
                    if dot_d_path.is_dir() {
                        for custom_file in dot_d_path.read_dir()? {
                            let custom_file_path = custom_file?.path();
                            if let Some("toml") =
                                custom_file_path.extension().and_then(|p| p.to_str())
                            {
                                figment = figment.merge(Toml::file(custom_file_path));
                            }
                        }
                    }
                }

                let mut new: V = figment.extract()?;
                new.set_path(file.path());
                let new = Rc::new(new);
                m.entry(new.id().clone())
                    .and_modify(|old| {
                        tracing::warn!(
                            "Duplicate configs for id: {}, {:?} and {:?}, later will be used",
                            old.id(),
                            old.path(),
                            new.path()
                        );
                        *old = new.clone();
                    })
                    .or_insert(new.clone());
                tracing::debug!("Load {} from {:?}", new.id(), file.path());
            }
        }
    }
    Ok(m)
}

fn init_default<'de, T>(s: &str) -> Result<T>
where
    T: Deserialize<'de>,
{
    let figment = Figment::new().merge(Toml::string(s));
    Ok(figment.extract()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use xkeysym::Keysym;

    fn layout_config(layout: &str) -> Config {
        init_default(&format!(
            "key_area_layout_folders = ['/dev/null/unused']\n\
             key_set_folders = ['/dev/null/unused']\n\
             theme_folders = ['/dev/null/unused']\n\
             custom_action_folders = ['/dev/null/unused']\n{layout}"
        ))
        .unwrap()
    }

    #[test]
    fn jis_layouts_resolve_for_english_and_mozc() {
        let store = Store::load(&layout_config("")).unwrap();
        for (portrait, name) in [(false, "jis-landscape"), (true, "jis-portrait")] {
            for im in ["keyboard-jp", "mozc"] {
                let layout = store.resolve_layout(im, portrait, name, None);
                assert_eq!(layout.name(), name);
                let keys = layout.key_mappings();
                assert!(keys.values().all(|key| store.key(key).is_some()));
                assert_eq!(
                    keys.values()
                        .filter(|id| store.key(id).unwrap().kana().is_some())
                        .count(),
                    48,
                );

                let three = store.key(&keys["k_three"]).unwrap();
                assert_eq!(three.kana(), Some("あ"));
                assert_eq!(
                    three.key_value(true, false, false).keysym(),
                    Keysym::numbersign
                );
                assert_eq!(three.key_value(true, false, false).keycode(), Some(-12));

                let kana = store.key(&keys["k_kana"]).unwrap();
                assert_eq!(kana.key_value(false, false, true).keysym(), Keysym::Romaji);
                assert_eq!(kana.key_value(false, false, true).keycode(), Some(101));

                let yen = store.key(&keys["k_yen"]).unwrap();
                let ro = store.key(&keys["k_ro"]).unwrap();
                assert_eq!(yen.primary().keysym(), ro.primary().keysym());
                assert_eq!(yen.primary().keycode(), Some(132));
                assert_eq!(ro.primary().keycode(), Some(97));
                assert_eq!(ro.kana(), Some("ろ"));
            }
        }
    }

    #[test]
    fn auto_follows_detection_and_respects_manual_overrides() {
        let store = Store::load(&layout_config(
            "[im_layout_mapping.landscape]\nmozc = 'us-kana-landscape'",
        ))
        .unwrap();
        assert_eq!(
            store
                .resolve_layout("keyboard-jp", false, AUTO_LAYOUT, Some("jp"))
                .name(),
            "jis-landscape"
        );
        assert_eq!(
            store
                .resolve_layout("mozc", true, AUTO_LAYOUT, Some("jp"))
                .name(),
            "jis-portrait"
        );
        assert_eq!(
            store
                .resolve_layout("mozc", false, AUTO_LAYOUT, Some("jp"))
                .name(),
            "us-kana-landscape"
        );
        assert_eq!(
            store
                .resolve_layout("keyboard-jp", false, AUTO_LAYOUT, Some("us"))
                .name(),
            "default-landscape"
        );
        assert_eq!(
            store
                .resolve_layout("keyboard-jp", false, AUTO_LAYOUT, Some("jp-kana"))
                .name(),
            "default-landscape"
        );
        assert_eq!(
            store
                .resolve_layout("keyboard-jp", false, "", Some("jp"))
                .name(),
            "default-landscape"
        );
    }

    #[test]
    fn us_kana_is_selectable_with_us_key_events() {
        let store = Store::load(&layout_config("")).unwrap();
        for (portrait, name) in [(false, "us-kana-landscape"), (true, "us-kana-portrait")] {
            assert!(
                store
                    .layout_choices(portrait)
                    .iter()
                    .any(|(id, _)| id == name)
            );
            let layout = store.resolve_layout("mozc", portrait, name, None);
            let keys = layout.key_mappings();
            assert!(keys.values().all(|key| store.key(key).is_some()));
            assert_eq!(
                keys.values()
                    .filter(|id| store.key(id).unwrap().kana().is_some())
                    .count(),
                47
            );
            let two = keys
                .values()
                .find_map(|id| (id.key_name() == "k_two").then(|| store.key(id).unwrap()))
                .unwrap();
            assert_eq!(two.kana(), Some("ふ"));
            assert_eq!(two.key_value(true, false, false).keysym(), Keysym::at);
            assert_eq!(two.key_value(true, false, false).keycode(), Some(-11));
        }
    }

    #[test]
    fn us_layouts_are_still_the_defaults() {
        let store = Store::load(&layout_config("")).unwrap();
        for (portrait, name) in [(false, "default-landscape"), (true, "default-portrait")] {
            let layout = store.resolve_layout("keyboard-us", portrait, "", None);
            assert_eq!(layout.name(), name);
            assert!(
                layout
                    .key_mappings()
                    .values()
                    .all(|id| { store.key(id).is_some_and(|key| key.kana().is_none()) })
            );
        }
    }
}
