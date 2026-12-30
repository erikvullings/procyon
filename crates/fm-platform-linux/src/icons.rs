//! File icons from the icon theme (freedesktop Icon Theme and shared MIME-info specs, task 0496).
//!
//! A file's icon names come from its name alone: the MIME type of its glob in `mime/globs2`,
//! then that type's entry in `mime/icons` and `mime/generic-icons`.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use fm_platform::PlatformError;
use resvg::{tiny_skia, usvg};

/// Pixels of a rendered icon: twice the list's 16 px, for dense displays.
const SIZE: u32 = 32;
/// Largest theme file read.
const MAX_ICON_BYTES: u64 = 2 * 1024 * 1024;

/// A name that stays inside the folder it is looked up in.
fn is_plain_name(name: &str) -> bool {
    let mut components = Path::new(name).components();
    matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none()
}

struct Glob {
    weight: u32,
    mime: String,
    /// Lower case; `*suffix` or a whole file name.
    pattern: String,
}

/// The parts of the shared MIME database needed to name icons.
#[derive(Default)]
struct MimeDatabase {
    globs: Vec<Glob>,
    icons: HashMap<String, String>,
    generic_icons: HashMap<String, String>,
}

impl MimeDatabase {
    /// Reads `<data>/mime` of each data directory, earlier directories winning.
    fn load(data_directories: &[PathBuf]) -> Self {
        let mut database = Self::default();
        for data in data_directories {
            let mime = data.join("mime");
            let globs = std::fs::read_to_string(mime.join("globs2")).unwrap_or_default();
            database.globs.extend(globs.lines().filter_map(|line| {
                let mut fields = line.split(':');
                let weight = fields.next()?.parse().ok()?;
                Some(Glob {
                    weight,
                    mime: fields.next()?.to_owned(),
                    pattern: fields.next()?.to_lowercase(),
                })
            }));
            for (file, map) in [
                ("icons", &mut database.icons),
                ("generic-icons", &mut database.generic_icons),
            ] {
                let text = std::fs::read_to_string(mime.join(file)).unwrap_or_default();
                for (mime, icon) in text.lines().filter_map(|line| line.split_once(':')) {
                    map.entry(mime.to_owned())
                        .or_insert_with(|| icon.to_owned());
                }
            }
        }
        database
    }

    /// The MIME type of a file of this name: the heaviest, then longest, matching glob.
    fn mime_type(&self, name: &str) -> Option<&str> {
        let name = name.to_lowercase();
        self.globs
            .iter()
            .filter(|glob| match glob.pattern.strip_prefix('*') {
                Some(suffix) => !suffix.contains(['*', '?', '[']) && name.ends_with(suffix),
                None => name == glob.pattern,
            })
            .max_by_key(|glob| (glob.weight, glob.pattern.len()))
            .map(|glob| glob.mime.as_str())
    }

    /// Icon names for a MIME type, most specific first.
    fn icon_names(&self, mime: &str) -> Vec<String> {
        let mut names = Vec::new();
        names.extend(self.icons.get(mime).cloned());
        names.push(mime.replace('/', "-"));
        names.extend(self.generic_icons.get(mime).cloned());
        if let Some((major, _)) = mime.split_once('/') {
            names.push(format!("{major}-x-generic"));
        }
        names
    }
}

/// One folder of a theme, from its `index.theme` section.
#[derive(Debug, Clone)]
struct ThemeFolder {
    path: String,
    size: u32,
    min: u32,
    max: u32,
}

impl ThemeFolder {
    /// How far this folder is from `size`; zero when it serves it.
    fn distance(&self, size: u32) -> u32 {
        if size < self.min {
            self.min - size
        } else {
            size.saturating_sub(self.max)
        }
    }
}

fn parse_index(text: &str) -> (Vec<String>, Vec<ThemeFolder>) {
    let mut sections: HashMap<&str, HashMap<&str, &str>> = HashMap::new();
    let mut order = Vec::new();
    let mut current = "";
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            current = name;
            order.push(name);
        } else if let Some((key, value)) = line.split_once('=') {
            sections
                .entry(current)
                .or_default()
                .insert(key.trim(), value.trim());
        }
    }
    let parents = sections
        .get("Icon Theme")
        .and_then(|theme| theme.get("Inherits"))
        .map(|list| list.split(',').map(|s| s.trim().to_owned()).collect())
        .unwrap_or_default();
    let folders = order
        .into_iter()
        .filter_map(|name| {
            let section = sections.get(name)?;
            let number = |key: &str| section.get(key).and_then(|v| v.parse::<u32>().ok());
            let size = number("Size")?;
            if number("Scale").unwrap_or(1) != 1 || Path::new(name).is_absolute() {
                return None;
            }
            if name.split('/').any(|part| part == "..") {
                return None;
            }
            let (min, max) = match section.get("Type").copied() {
                Some("Fixed") => (size, size),
                Some("Scalable") => (
                    number("MinSize").unwrap_or(size),
                    number("MaxSize").unwrap_or(size),
                ),
                _ => {
                    let threshold = number("Threshold").unwrap_or(2);
                    (
                        size.saturating_sub(threshold),
                        size.saturating_add(threshold),
                    )
                }
            };
            Some(ThemeFolder {
                path: name.to_owned(),
                size,
                min,
                max,
            })
        })
        .collect();
    (parents, folders)
}

/// The theme chain: every theme's folders with their parsed index, the chosen theme first.
struct Theme {
    folders: Vec<(Vec<PathBuf>, Vec<ThemeFolder>)>,
}

impl Theme {
    fn load(icon_directories: &[PathBuf], preferred: &[String]) -> Self {
        let mut queue: VecDeque<String> = preferred.iter().cloned().collect();
        let mut seen = BTreeSet::from(["hicolor".to_owned()]);
        let mut folders = Vec::new();
        let mut hicolor_done = false;
        loop {
            let name = match queue.pop_front() {
                Some(name) if is_plain_name(&name) && seen.insert(name.clone()) => name,
                Some(_) => continue,
                // Every theme falls back to hicolor, last.
                None if !hicolor_done => {
                    hicolor_done = true;
                    "hicolor".to_owned()
                }
                None => break,
            };
            let roots: Vec<PathBuf> = icon_directories
                .iter()
                .map(|directory| directory.join(&name))
                .filter(|directory| directory.is_dir())
                .collect();
            let Some(index) = roots
                .iter()
                .find_map(|root| std::fs::read_to_string(root.join("index.theme")).ok())
            else {
                continue;
            };
            let (parents, sections) = parse_index(&index);
            queue.extend(parents);
            folders.push((roots, sections));
        }
        Self { folders }
    }

    /// The best file for the first of `names` any theme has, preferring the theme over the name.
    fn find(&self, names: &[String], size: u32) -> Option<PathBuf> {
        for (roots, folders) in &self.folders {
            let mut ordered: Vec<&ThemeFolder> = folders.iter().collect();
            // Exact sizes first, then the closest, larger before smaller.
            ordered.sort_by_key(|folder| (folder.distance(size), folder.size < size));
            for name in names.iter().filter(|name| is_plain_name(name)) {
                for folder in &ordered {
                    for root in roots {
                        for extension in ["png", "svg"] {
                            let file = root.join(&folder.path).join(format!("{name}.{extension}"));
                            if file.is_file() {
                                return Some(file);
                            }
                        }
                    }
                }
            }
        }
        None
    }
}

fn read_bounded(path: &Path) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_ICON_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= MAX_ICON_BYTES).then_some(bytes)
}

/// The icon file as PNG bytes; SVG is rendered without reading anything but the file itself.
fn png(path: &Path) -> Option<Vec<u8>> {
    let bytes = read_bounded(path)?;
    if path.extension().is_some_and(|extension| extension == "png") {
        return Some(bytes);
    }
    let options = usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..usvg::Options::default()
    };
    let tree = usvg::Tree::from_data(&bytes, &options).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new(SIZE, SIZE)?;
    let size = tree.size();
    let scale = (SIZE as f32 / size.width()).min(SIZE as f32 / size.height());
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap.encode_png().ok()
}

/// Looks icons up in one set of directories and themes.
pub(crate) struct Icons {
    mime: MimeDatabase,
    theme: Theme,
    cache: Mutex<HashMap<Vec<String>, Option<Vec<u8>>>>,
}

impl Icons {
    pub(crate) fn new(
        data_directories: &[PathBuf],
        icon_directories: &[PathBuf],
        themes: &[String],
    ) -> Self {
        Self {
            mime: MimeDatabase::load(data_directories),
            theme: Theme::load(icon_directories, themes),
            cache: Mutex::new(HashMap::new()),
        }
    }

    /// The current user's icons, read once.
    pub(crate) fn of_environment() -> &'static Self {
        static ICONS: OnceLock<Icons> = OnceLock::new();
        ICONS.get_or_init(|| {
            let home = std::env::var_os("HOME").map(PathBuf::from);
            let mut data: Vec<PathBuf> = std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .or_else(|| home.as_ref().map(|home| home.join(".local/share")))
                .into_iter()
                .collect();
            let system = std::env::var_os("XDG_DATA_DIRS")
                .filter(|list| !list.is_empty())
                .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
            data.extend(std::env::split_paths(&system));
            data.retain(|path| path.is_absolute());
            let icons: Vec<PathBuf> = home
                .map(|home| home.join(".icons"))
                .into_iter()
                .chain(data.iter().map(|directory| directory.join("icons")))
                .collect();
            Self::new(&data, &icons, &theme_names())
        })
    }

    /// The PNG icon of a file or folder named like `path`.
    pub(crate) fn icon(&self, path: &Path, is_directory: bool) -> Result<Vec<u8>, PlatformError> {
        let not_found = || PlatformError::NotFound {
            path: path.display().to_string(),
        };
        let names = if is_directory {
            vec!["folder".to_owned(), "inode-directory".to_owned()]
        } else {
            let name = path.file_name().ok_or_else(not_found)?.to_string_lossy();
            // An unknown type keeps the application's own file icon.
            let mime = self.mime.mime_type(&name).ok_or_else(not_found)?;
            self.mime.icon_names(mime)
        };
        let mut cache = self.cache.lock().unwrap_or_else(|error| error.into_inner());
        cache
            .entry(names)
            .or_insert_with_key(|names| self.theme.find(names, SIZE).and_then(|file| png(&file)))
            .clone()
            .ok_or_else(not_found)
    }
}

/// `theme` from `[Icons] Theme=` (KDE) or `gtk-icon-theme-name=` (GTK settings).
fn setting(file: &Path, section: &str, key: &str) -> Option<String> {
    let text = std::fs::read_to_string(file).ok()?;
    let mut inside = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line == section;
        } else if inside
            && let Some((found, value)) = line.split_once('=')
            && found.trim() == key
        {
            return Some(value.trim().to_owned());
        }
    }
    None
}

/// The themes to look in: the desktop's chosen one, then the usual two.
fn theme_names() -> Vec<String> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")));
    let kde = || setting(&config.as_ref()?.join("kdeglobals"), "[Icons]", "Theme");
    let gtk = || {
        let output = std::process::Command::new("gsettings")
            .args(["get", "org.gnome.desktop.interface", "icon-theme"])
            .stdin(std::process::Stdio::null())
            .output()
            .ok()
            .filter(|output| output.status.success());
        output
            .map(|output| {
                String::from_utf8_lossy(&output.stdout)
                    .trim()
                    .trim_matches('\'')
                    .to_owned()
            })
            .filter(|name| !name.is_empty())
            .or_else(|| {
                setting(
                    &config.as_ref()?.join("gtk-3.0/settings.ini"),
                    "[Settings]",
                    "gtk-icon-theme-name",
                )
            })
    };
    let is_kde = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktop| desktop.contains("KDE"));
    let chosen = if is_kde {
        kde().or_else(gtk)
    } else {
        gtk().or_else(kde)
    };
    chosen
        .into_iter()
        .chain(["Adwaita".to_owned(), "breeze".to_owned()])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SVG: &str = "<svg xmlns='http://www.w3.org/2000/svg' width='16' height='16'>\
        <rect width='16' height='16' fill='red'/></svg>";

    fn write(path: &Path, content: &[u8]) {
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        std::fs::write(path, content).expect("fixture");
    }

    fn icons(root: &Path) -> Icons {
        write(
            &root.join("mime/globs2"),
            b"# comment\n50:text/plain:*.txt\n60:application/x-compressed-tar:*.tar.gz\n\
              50:application/gzip:*.gz\n50:text/x-makefile:makefile\n50:text/x-evil:*.evil\n",
        );
        write(&root.join("mime/icons"), b"text/x-evil:../../../outside\n");
        write(
            &root.join("mime/generic-icons"),
            b"application/x-compressed-tar:package-x-generic\n",
        );
        write(
            &root.join("icons/Mine/index.theme"),
            b"[Icon Theme]\nName=Mine\nInherits=Parent\nDirectories=32/mimetypes,48/places\n\
              [32/mimetypes]\nSize=32\nType=Fixed\n[48/places]\nSize=48\n",
        );
        write(
            &root.join("icons/Parent/index.theme"),
            b"[Icon Theme]\nName=Parent\nDirectories=scalable\n\
              [scalable]\nSize=16\nType=Scalable\nMinSize=8\nMaxSize=512\n",
        );
        write(
            &root.join("icons/Mine/32/mimetypes/text-plain.png"),
            b"mine",
        );
        write(
            &root.join("icons/Mine/32/mimetypes/package-x-generic.png"),
            b"package",
        );
        write(&root.join("icons/Mine/48/places/folder.png"), b"folder");
        write(
            &root.join("icons/Parent/scalable/text-x-makefile.svg"),
            SVG.as_bytes(),
        );
        write(&root.join("outside.png"), b"outside");
        Icons::new(
            &[root.to_path_buf()],
            &[root.join("icons")],
            &["Mine".to_owned()],
        )
    }

    #[test]
    fn a_file_gets_the_theme_icon_of_its_type() {
        let root = tempfile::tempdir().expect("root");
        let icons = icons(root.path());
        let icon = |name: &str| icons.icon(Path::new(name), false).expect(name);

        assert_eq!(icon("Notes.TXT"), b"mine");
        // The heavier, longer glob wins and its generic icon serves.
        assert_eq!(icon("a.tar.gz"), b"package");
        assert_eq!(
            icons.icon(Path::new("dir"), true).expect("folder"),
            b"folder"
        );
    }

    #[test]
    fn an_inherited_svg_icon_is_rendered_to_png() {
        let root = tempfile::tempdir().expect("root");

        let icon = icons(root.path())
            .icon(Path::new("Makefile"), false)
            .expect("icon");

        assert!(icon.starts_with(b"\x89PNG\r\n\x1a\n"), "{icon:?}");
    }

    #[test]
    fn unknown_types_and_names_leading_out_of_the_theme_find_nothing() {
        let root = tempfile::tempdir().expect("root");
        let icons = icons(root.path());

        for name in ["a.unknown", "x.evil"] {
            assert!(matches!(
                icons.icon(Path::new(name), false),
                Err(PlatformError::NotFound { .. })
            ));
        }
    }
}
