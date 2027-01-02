//! MilkDrop preset discovery and rotation for projectM.
//!
//! Presets are user-installed (their licences vary, so none ship with
//! StepStream): `*.milk` files anywhere under `<config>/Visualizer` or a
//! `Visualizer` folder next to the executable. "Curated" mode uses the
//! names listed in a `curated.txt` at the root of either folder; without
//! one it picks the lighter half (smallest files: fewer custom shapes,
//! waves and shader code, so cheaper to render).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use stepcraft_chart::{PresetCue, Song};
use stepcraft_config::VisualizerPresets;

/// The preset folders' name.
pub const DIR_NAME: &str = "Visualizer";
/// List of curated preset names, at the root of a preset folder.
pub const CURATED_FILE: &str = "curated.txt";
/// Where a song's folder has the pictures that its own presets use.
const SONG_TEXTURES: &str = "textures";
/// Deepest folder level searched below a preset folder.
const MAX_DEPTH: usize = 6;

/// Where presets are looked for: `<config>/Visualizer`, then
/// `<exe dir>/Visualizer`.
pub fn preset_dirs(config_dir: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![config_dir.join(DIR_NAME)];
    if let Some(exe_dir) = stepcraft_config::assets::program_dir() {
        let d = exe_dir.join(DIR_NAME);
        if !dirs.contains(&d) {
            dirs.push(d);
        }
    }
    dirs
}

/// One preset file found on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preset {
    pub path: PathBuf,
    /// Path below its preset folder, `/`-separated (what curated.txt lists).
    pub rel: String,
    pub size: u64,
}

/// Whether a file is a preset, by its name.
pub fn is_preset(path: &Path) -> bool {
    path.extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("milk"))
}

/// Whether a file of a preset pack is any use here: a preset, a picture, or a
/// text (who made it, its licence).
pub fn belongs_to_a_pack(path: &Path) -> bool {
    let has = |ext: &str| {
        path.extension()
            .is_some_and(|x| x.eq_ignore_ascii_case(ext))
    };
    is_preset(path) || has("md") || has("txt") || IMAGE_EXTENSIONS.iter().any(|e| has(e))
}

/// Whether there is a preset in these folders; stops at the first.
pub fn any(dirs: &[PathBuf]) -> bool {
    fn below(dir: &Path, depth: usize) -> bool {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return false;
        };
        rd.flatten().any(|e| match e.file_type() {
            Ok(t) if t.is_dir() => depth < MAX_DEPTH && below(&e.path(), depth + 1),
            Ok(_) => is_preset(&e.path()),
            Err(_) => false,
        })
    }
    dirs.iter().any(|d| below(d, 0))
}

fn walk(root: &Path, dir: &Path, depth: usize, out: &mut Vec<Preset>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let path = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if depth < MAX_DEPTH {
                walk(root, &path, depth + 1, out);
            }
        } else if is_preset(&path) {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            let size = e.metadata().map_or(0, |m| m.len());
            out.push(Preset { path, rel, size });
        }
    }
}

/// Curated names: one preset per line (file name or path below the preset
/// folder, case-insensitive); a line ending in `/` takes a whole folder;
/// lines starting with `#` are comments.
fn curated_names(dirs: &[PathBuf]) -> Option<Vec<String>> {
    let mut names = Vec::new();
    let mut found = false;
    for d in dirs {
        if let Ok(text) = std::fs::read_to_string(d.join(CURATED_FILE)) {
            found = true;
            for line in text.lines() {
                let line = line.trim();
                if !line.is_empty() && !line.starts_with('#') {
                    names.push(line.replace('\\', "/").to_lowercase());
                }
            }
        }
    }
    found.then_some(names)
}

fn matches_curated(p: &Preset, names: &[String]) -> bool {
    let rel = p.rel.to_lowercase();
    let file = rel.rsplit('/').next().unwrap_or(&rel);
    names.iter().any(|n| {
        if let Some(folder) = n.strip_suffix('/') {
            rel.starts_with(&format!("{folder}/"))
        } else {
            let full = if n.ends_with(".milk") {
                n.clone()
            } else {
                format!("{n}.milk")
            };
            rel == full || file == full
        }
    })
}

/// Every preset installed, sorted by path below their folder.
pub fn installed(dirs: &[PathBuf]) -> Vec<Preset> {
    let mut all = Vec::new();
    for d in dirs {
        walk(d, d, 0, &mut all);
    }
    all.sort_by_key(|p| p.rel.to_lowercase());
    all.dedup_by(|a, b| a.path == b.path);
    all
}

/// Finds the presets to rotate through, sorted by path below their folder.
pub fn scan(dirs: &[PathBuf], mode: VisualizerPresets) -> Vec<Preset> {
    choose(installed(dirs), dirs, mode)
}

/// Those of `all` that `mode` rotates through.
pub fn choose(all: Vec<Preset>, dirs: &[PathBuf], mode: VisualizerPresets) -> Vec<Preset> {
    if mode == VisualizerPresets::All || all.len() <= 1 {
        return all;
    }
    if let Some(names) = curated_names(dirs) {
        let picked: Vec<Preset> = all
            .iter()
            .filter(|p| matches_curated(p, &names))
            .cloned()
            .collect();
        if !picked.is_empty() {
            return picked;
        }
        log::warn!("visualizer: {CURATED_FILE} names no installed preset; using the lighter half");
    }
    // The lighter half: smallest files (ties by name).
    let mut by_size: Vec<usize> = (0..all.len()).collect();
    by_size.sort_by_key(|&i| all[i].size);
    let keep: HashSet<usize> = by_size[..all.len().div_ceil(2)].iter().copied().collect();
    all.into_iter()
        .enumerate()
        .filter(|(i, _)| keep.contains(i))
        .map(|(_, p)| p)
        .collect()
}

/// The presets that come with the game, drawn for it: only songs that ask for
/// one show them.
pub fn shipped() -> Vec<Preset> {
    installed(&shipped_dirs())
}

/// Where the game's own presets and their pictures are.
fn shipped_dirs() -> Vec<PathBuf> {
    crate::assets::asset_dirs()
        .into_iter()
        .map(|d| d.join("visualizer").join("presets"))
        .collect()
}

/// The preset a song asks for by name (as a line in curated.txt), the
/// player's own first. Or by the whole path of one in the song's folder
/// ([`bring_own`]).
pub fn named(name: &str, own: &[Preset], shipped: &[Preset]) -> Option<Preset> {
    if let Some(dir) = song_folder(name) {
        let path = PathBuf::from(name);
        let last = |p: &Path| {
            p.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        };
        return Some(Preset {
            rel: format!("{}/{}", last(&dir), last(&path)),
            size: std::fs::metadata(&path).ok()?.len(),
            path,
        });
    }
    let name = [name.trim().replace('\\', "/").to_lowercase()];
    own.iter()
        .chain(shipped)
        .find(|p| matches_curated(p, &name))
        .cloned()
}

/// The song's folder, when `name` is one of its own presets.
pub fn song_folder(name: &str) -> Option<PathBuf> {
    let path = Path::new(name);
    path.is_absolute()
        .then(|| path.parent().map(Path::to_path_buf))?
}

/// Lets a song use the presets in its own folder: a name it asks for means the
/// one there before any other. Without `#STEPSTREAMPRESETS` they show one
/// after another, each for the same share of the song.
pub fn bring_own(song: &mut Song, dir: &Path) {
    let Ok(rd) = std::path::absolute(dir).and_then(std::fs::read_dir) else {
        return;
    };
    let mut own: Vec<(String, String)> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("milk"))
        })
        .filter_map(|p| {
            let stem = p.file_stem()?.to_str()?.to_lowercase();
            Some((stem, p.to_str()?.to_string()))
        })
        .collect();
    own.sort();
    if own.is_empty() {
        return;
    }
    if song.preset_cues.is_empty() {
        let notes = song.charts.iter().flat_map(|c| &c.notes);
        let end = notes.map(|n| n.beat()).fold(0.0, f64::max);
        let share = end / own.len() as f64;
        song.preset_cues = own
            .into_iter()
            .enumerate()
            .map(|(i, (_, path))| PresetCue {
                // The first one from before the first beat.
                beat: if i == 0 { f64::MIN } else { share * i as f64 },
                preset: Some(path),
            })
            .collect();
        return;
    }
    for name in song
        .preset_cues
        .iter_mut()
        .filter_map(|c| c.preset.as_mut())
    {
        let asked = name.to_lowercase();
        let asked = asked.strip_suffix(".milk").unwrap_or(&asked);
        if let Some((_, path)) = own.iter().find(|(stem, _)| stem == asked) {
            name.clone_from(path);
        }
    }
}

/// How much is going on in a picked preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Energy {
    /// While something is explained or shown.
    Calm,
    Steady,
    /// Songs and last tests.
    Big,
}

/// Presets picked by hand for a screen that says itself when the next one
/// comes ([`super::Visualizer::next_of`]).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Picks {
    /// As a line in curated.txt names them.
    pub names: Vec<(String, Energy)>,
    /// Else in the order listed.
    pub shuffle: bool,
}

/// The lessons' picks: `lessons.txt` in a preset folder (the player's own),
/// else the one shipped with the game.
pub const LESSONS_FILE: &str = "lessons.txt";

impl Picks {
    /// `[calm]`, `[steady]` and `[big]` head the lists; `#` starts a comment.
    pub fn parse(text: &str) -> Vec<(String, Energy)> {
        let mut energy = Energy::Steady;
        let mut out = Vec::new();
        for line in text.lines().map(str::trim) {
            match line.to_lowercase().as_str() {
                "[calm]" => energy = Energy::Calm,
                "[steady]" => energy = Energy::Steady,
                "[big]" => energy = Energy::Big,
                l if l.is_empty() || l.starts_with('#') => {}
                l => out.push((l.replace('\\', "/"), energy)),
            }
        }
        out
    }

    pub fn lessons(preset_dirs: &[PathBuf]) -> Vec<(String, Energy)> {
        let own = preset_dirs.iter().map(|d| d.join(LESSONS_FILE));
        let shipped = crate::assets::asset_dirs()
            .into_iter()
            .map(|d| d.join("visualizer").join(LESSONS_FILE));
        own.chain(shipped)
            .find_map(|p| std::fs::read_to_string(p).ok())
            .map(|t| Self::parse(&t))
            .unwrap_or_default()
    }

    /// The installed ones, in the order listed.
    fn of(&self, all: &[Preset]) -> Vec<(Preset, Energy)> {
        let mut out: Vec<(Preset, Energy)> = Vec::new();
        for (name, energy) in &self.names {
            let name = std::slice::from_ref(name);
            for p in all.iter().filter(|p| matches_curated(p, name)) {
                if !out.iter().any(|(o, _)| o.path == p.path) {
                    out.push((p.clone(), *energy));
                }
            }
        }
        out
    }
}

/// The presets to show: the installed picks with their energy, or without
/// any of those the usual rotation (no energies).
pub fn line_up(
    all: &[Preset],
    dirs: &[PathBuf],
    mode: VisualizerPresets,
    picks: Option<&Picks>,
) -> (Vec<Preset>, Vec<Energy>) {
    let picked = picks.map(|p| p.of(all)).unwrap_or_default();
    if picked.is_empty() {
        return (choose(all.to_vec(), dirs, mode), Vec::new());
    }
    picked.into_iter().unzip()
}

/// Image files projectM loads as textures.
const IMAGE_EXTENSIONS: [&str; 7] = ["jpg", "jpeg", "dds", "png", "tga", "bmp", "dib"];

/// Texture folders for presets that use images: the song's folder while one of
/// its own shows, then the player's presets, then the game's own: only the folders that hold images. projectM goes through every file below these folders again for each
/// preset that uses an image, which took 0.6 s a time when they included the
/// 9,795 presets of Cream of the Crop.
pub fn texture_dirs(dirs: &[PathBuf], song: Option<&Path>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(song) = song {
        // Its own pictures, not its banner and background.
        out.extend(Some(song.join(SONG_TEXTURES)).filter(|d| d.is_dir()));
    }
    out.extend(folders_with_images(dirs));
    out.extend(folders_with_images(&shipped_dirs()));
    out
}

/// A preset made for a song may be so dark that nothing is left of it at the
/// brightness of the others. It then says how many times brighter it wants to
/// be, in a comment: `// Light in songs: 2.2` (1 to [`LIGHT_MOST`]).
///
/// One that is a scene to look at can also ask for a clear view of it, with
/// `// Clear view in songs: yes`: the one-player graphs go away while it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InSongs {
    pub light: f32,
    pub clear_view: bool,
}

impl InSongs {
    /// A preset that asks for nothing, as nearly all do.
    pub const USUAL: InSongs = InSongs {
        light: 1.0,
        clear_view: false,
    };

    pub fn of(path: &Path) -> Self {
        std::fs::read(path).map_or(Self::USUAL, |b| {
            let milk = String::from_utf8_lossy(&b);
            InSongs {
                light: light_in(&milk),
                clear_view: clear_view_in(&milk),
            }
        })
    }
}

/// The most a preset can ask for: a bright one would drown the notes.
const LIGHT_MOST: f32 = 2.5;

fn light_in(milk: &str) -> f32 {
    milk.lines()
        .find_map(|l| l.trim().strip_prefix("// Light in songs:"))
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .map_or(1.0, |v| v.clamp(1.0, LIGHT_MOST))
}

fn clear_view_in(milk: &str) -> bool {
    milk.lines()
        .find_map(|l| l.trim().strip_prefix("// Clear view in songs:"))
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("yes"))
}

fn folders_with_images(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for d in dirs {
        image_folders(d, 0, &mut out);
    }
    out
}

/// Adds the topmost folders at or below `dir` that hold images (projectM
/// searches their subfolders itself).
fn image_folders(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut subfolders = Vec::new();
    for e in rd.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        let path = e.path();
        // A linked folder counts as a folder.
        if ft.is_dir() || (ft.is_symlink() && path.is_dir()) {
            subfolders.push(path);
        } else if path.extension().is_some_and(|x| {
            IMAGE_EXTENSIONS
                .iter()
                .any(|known| x.eq_ignore_ascii_case(known))
        }) {
            out.push(dir.to_path_buf());
            return;
        }
    }
    if depth < MAX_DEPTH {
        subfolders.sort();
        for s in subfolders {
            image_folders(&s, depth + 1, out);
        }
    }
}

/// Which preset comes next: shuffled (no repeats until all have shown) or
/// in order, skipping presets that failed to load.
#[derive(Debug, Clone)]
pub struct Rotation {
    len: usize,
    shuffle: bool,
    order: Vec<usize>,
    pos: usize,
    last: Option<usize>,
    bad: HashSet<usize>,
    rng: u64,
}

impl Rotation {
    pub fn new(len: usize, shuffle: bool, seed: u64) -> Self {
        let mut r = Rotation {
            len,
            shuffle,
            order: Vec::new(),
            pos: 0,
            last: None,
            bad: HashSet::new(),
            rng: seed | 1,
        };
        r.refill();
        r
    }

    fn rand(&mut self) -> u64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        self.rng
    }

    fn refill(&mut self) {
        self.order = (0..self.len).collect();
        if self.shuffle {
            for i in (1..self.order.len()).rev() {
                let j = (self.rand() % (i as u64 + 1)) as usize;
                self.order.swap(i, j);
            }
            // Don't show the same preset twice in a row across rounds.
            if self.order.len() > 1 && self.order.first() == self.last.as_ref() {
                let n = self.order.len();
                self.order.swap(0, n - 1);
            }
        }
        self.pos = 0;
    }

    /// The next preset to show, or None when every preset is bad.
    pub fn next_preset(&mut self) -> Option<usize> {
        if self.bad.len() >= self.len {
            return None;
        }
        loop {
            if self.pos >= self.order.len() {
                self.refill();
            }
            let i = self.order[self.pos];
            self.pos += 1;
            if !self.bad.contains(&i) {
                self.last = Some(i);
                return Some(i);
            }
        }
    }

    /// The next preset `fits` takes, before any other of this round; just the
    /// next one if no usable preset fits.
    pub fn next_where(&mut self, fits: impl Fn(usize) -> bool) -> Option<usize> {
        let good = |r: &Self, i: usize| fits(i) && !r.bad.contains(&i);
        if !(0..self.len).any(|i| good(self, i)) {
            return self.next_preset();
        }
        let find = |r: &Self| {
            let mut at = (r.pos..r.order.len()).filter(|&k| good(r, r.order[k]));
            let first = at.next()?;
            // Not the one showing, if there is another.
            if Some(r.order[first]) == r.last {
                return at.next().or(Some(first));
            }
            Some(first)
        };
        let at = match find(self) {
            Some(k) => k,
            None => {
                // The rest of this round stays for later.
                let rest = self.order.split_off(self.pos);
                self.refill();
                self.order.retain(|i| !rest.contains(i));
                self.order.splice(0..0, rest);
                find(self)?
            }
        };
        let i = self.order.remove(at);
        self.order.insert(self.pos, i);
        self.pos += 1;
        self.last = Some(i);
        Some(i)
    }

    /// Never pick preset `i` again (it failed to load).
    pub fn mark_bad(&mut self, i: usize) {
        if i < self.len {
            self.bad.insert(i);
        }
    }

    /// Presets still usable.
    pub fn usable(&self) -> usize {
        self.len - self.bad.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(p: &Path, bytes: usize) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, vec![b'x'; bytes]).unwrap();
    }

    #[test]
    fn scans_milk_files_recursively_and_curates() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("cfg").join(DIR_NAME);
        let b = tmp.path().join("exe").join(DIR_NAME);
        write(&a.join("Dancer/big.milk"), 9000);
        write(&a.join("Dancer/small.MILK"), 100);
        write(&a.join("Geo/mid.milk"), 500);
        write(&a.join("Geo/notes.txt"), 10);
        write(&b.join("tiny.milk"), 50);
        let dirs = vec![a.clone(), b.clone(), tmp.path().join("missing")];

        let all = scan(&dirs, VisualizerPresets::All);
        let rels: Vec<_> = all.iter().map(|p| p.rel.as_str()).collect();
        assert_eq!(
            rels,
            vec![
                "Dancer/big.milk",
                "Dancer/small.MILK",
                "Geo/mid.milk",
                "tiny.milk"
            ]
        );

        // No curated.txt: the lighter half.
        let light = scan(&dirs, VisualizerPresets::Curated);
        let rels: Vec<_> = light.iter().map(|p| p.rel.as_str()).collect();
        assert_eq!(rels, vec!["Dancer/small.MILK", "tiny.milk"]);

        // curated.txt: file names, paths, folders, comments.
        std::fs::write(
            a.join(CURATED_FILE),
            "# my favourites\nbig\nGeo/\n\n  TINY.milk  \n",
        )
        .unwrap();
        let cur = scan(&dirs, VisualizerPresets::Curated);
        let rels: Vec<_> = cur.iter().map(|p| p.rel.as_str()).collect();
        assert_eq!(rels, vec!["Dancer/big.milk", "Geo/mid.milk", "tiny.milk"]);

        // A curated list naming nothing installed falls back to the lighter half.
        std::fs::write(a.join(CURATED_FILE), "gone.milk\n").unwrap();
        assert_eq!(scan(&dirs, VisualizerPresets::Curated).len(), 2);
    }

    #[test]
    fn texture_folders_are_only_those_with_images() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join(DIR_NAME);
        for f in [
            "pack/Dancer/one.milk",
            "pack/Geo/two.milk",
            "pack/images/deep/a.PNG",
            "textures/b.jpg",
            "textures/more/c.jpg",
        ] {
            let p = root.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x").unwrap();
        }
        let missing = tmp.path().join("missing");
        assert_eq!(
            folders_with_images(&[root.clone(), missing]),
            vec![root.join("pack/images/deep"), root.join("textures")]
        );
    }

    /// Every picture a shipped preset samples comes with it: without one,
    /// projectM shows a plain picture and says nothing.
    #[test]
    fn shipped_presets_bring_their_pictures() {
        let folders = texture_dirs(&[], None);
        let mut sampled = 0;
        for p in shipped() {
            let text = std::fs::read_to_string(&p.path).unwrap();
            for name in text.split("sampler_stepstream_").skip(1) {
                let name: String = name
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                let file = format!("stepstream_{name}.jpg");
                assert!(
                    folders.iter().any(|d| d.join(&file).is_file()),
                    "{} needs {file}",
                    p.rel
                );
                sampled += 1;
            }
        }
        assert!(sampled > 0);
    }

    #[test]
    fn a_dark_preset_asks_for_light() {
        assert_eq!(
            light_in("[preset00]\n// Light in songs: 1.8\nzoom=1\n"),
            1.8
        );
        assert_eq!(light_in("// Light in songs: 40"), LIGHT_MOST);
        assert_eq!(light_in("// Light in songs: 0.1"), 1.0);
        assert_eq!(light_in("// Light in songs: NaN"), 1.0);
        assert_eq!(light_in("// Light in songs: lots"), 1.0);
        assert_eq!(light_in("zoom=1"), 1.0);
        let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/visualizer/presets");
        assert!(InSongs::of(&shipped.join("Black ship.milk")).light > 1.5);
        assert!(InSongs::of(&shipped.join("Cthulhu.milk")).light > 1.0);
        assert_eq!(InSongs::of(&shipped.join("Train.milk")), InSongs::USUAL);
        assert_eq!(InSongs::of(&shipped.join("none.milk")), InSongs::USUAL);
    }

    #[test]
    fn a_scene_asks_for_a_clear_view() {
        assert!(clear_view_in(
            "[preset00]\r\n// Clear view in songs: yes\r\nzoom=1\r\n"
        ));
        assert!(clear_view_in("// Clear view in songs: Yes"));
        assert!(!clear_view_in("// Clear view in songs: no"));
        assert!(!clear_view_in("// Clear view in songs:"));
        assert!(!clear_view_in("zoom=1"));
    }

    #[test]
    fn rotation_in_order_and_shuffled() {
        let mut r = Rotation::new(3, false, 1);
        let got: Vec<_> = (0..7).map(|_| r.next_preset().unwrap()).collect();
        assert_eq!(got, vec![0, 1, 2, 0, 1, 2, 0]);

        let mut r = Rotation::new(5, true, 42);
        let mut prev = None;
        for _ in 0..4 {
            let mut round: Vec<_> = (0..5).map(|_| r.next_preset().unwrap()).collect();
            assert_ne!(Some(round[0]), prev, "no repeat across rounds");
            prev = round.last().copied();
            round.sort();
            assert_eq!(round, vec![0, 1, 2, 3, 4], "each preset once per round");
        }
    }

    #[test]
    fn lessons_list_and_line_up() {
        let names = Picks::parse("# mine\nFirst\n[calm]\nA\\Two.milk\n\n[BIG]\nthree\n");
        assert_eq!(
            names,
            vec![
                ("first".to_string(), Energy::Steady),
                ("a/two.milk".to_string(), Energy::Calm),
                ("three".to_string(), Energy::Big),
            ]
        );
        let preset = |rel: &str| Preset {
            path: PathBuf::from(rel),
            rel: rel.into(),
            size: 1,
        };
        let all = [
            preset("A/Two.milk"),
            preset("B/other.milk"),
            preset("Three.milk"),
        ];
        let picks = Picks {
            names,
            shuffle: false,
        };
        let (list, energy) = line_up(&all, &[], VisualizerPresets::All, Some(&picks));
        assert_eq!(list, vec![all[0].clone(), all[2].clone()]);
        assert_eq!(energy, vec![Energy::Calm, Energy::Big]);
        // None installed, or none asked for: the usual ones.
        for (all, picks) in [(&all[1..2], Some(&picks)), (&all[..], None)] {
            let (list, energy) = line_up(all, &[], VisualizerPresets::All, picks);
            assert_eq!((list.len(), energy.len()), (all.len(), 0));
        }
    }

    #[test]
    fn a_song_finds_its_preset_by_name() {
        let preset = |rel: &str| Preset {
            path: PathBuf::from(rel),
            rel: rel.into(),
            size: 1,
        };
        let own = [preset("Mine/Rain.milk"), preset("Mine/Train.milk")];
        let ours = [preset("Train tunnel.milk"), preset("Train.milk")];
        let find = |name: &str, own: &[Preset]| named(name, own, &ours).map(|p| p.rel);
        assert_eq!(find("train", &own).as_deref(), Some("Mine/Train.milk"));
        assert_eq!(find("Train", &[]).as_deref(), Some("Train.milk"));
        assert_eq!(
            find("Train tunnel.milk", &own).as_deref(),
            Some("Train tunnel.milk")
        );
        assert_eq!(find("Mine\\Rain", &own).as_deref(), Some("Mine/Rain.milk"));
        assert_eq!(find("gone", &own), None);
        // The ones Useful Engine asks for come with the game.
        let shipped = shipped();
        for name in ["Train", "Train tunnel"] {
            assert!(named(name, &[], &shipped).is_some(), "{name}");
        }
    }

    #[test]
    fn rotation_by_kind_uses_all_of_a_kind_before_repeating() {
        for shuffle in [false, true] {
            let mut r = Rotation::new(9, shuffle, 5);
            let odd = |i: usize| i % 2 == 1;
            let mut got: Vec<_> = (0..4).map(|_| r.next_where(odd).unwrap()).collect();
            got.sort();
            assert_eq!(got, vec![1, 3, 5, 7]);
            // The next one is odd again, and the even ones are still to come.
            assert!(odd(r.next_where(odd).unwrap()));
            let mut even: Vec<_> = (0..5).map(|_| r.next_where(|i| !odd(i)).unwrap()).collect();
            even.sort();
            assert_eq!(even, vec![0, 2, 4, 6, 8]);
        }
        let mut r = Rotation::new(2, false, 5);
        r.mark_bad(1);
        assert_eq!(r.next_where(|i| i == 1), Some(0), "nothing fits: any");
        r.mark_bad(0);
        assert_eq!(r.next_where(|_| true), None);
    }

    #[test]
    fn rotation_skips_bad_presets() {
        let mut r = Rotation::new(3, true, 7);
        r.mark_bad(1);
        assert_eq!(r.usable(), 2);
        for _ in 0..10 {
            assert_ne!(r.next_preset(), Some(1));
        }
        r.mark_bad(0);
        r.mark_bad(2);
        assert_eq!(r.next_preset(), None);
        assert_eq!(Rotation::new(0, true, 1).next_preset(), None);
    }

    #[test]
    fn a_song_brings_its_own_presets() {
        let dir = tempfile::tempdir().unwrap();
        let song = dir.path().join("My Song");
        write(&song.join("Rain.milk"), 10);
        write(&song.join("fire.MILK"), 20);
        write(&song.join("textures/drop.png"), 5);
        write(&song.join("banner.png"), 5);
        let read = |cues: &str| {
            let steps = "#NOTEDATA:;\n#STEPSTYPE:dance-single;\n#METER:3;\n#NOTES:\n0000\n,\n1000\n,\n1000\n;";
            let text = format!("#TITLE:T;\n#BPMS:0=120;\n{cues}{steps}");
            let mut s = stepcraft_chart::parse_ssc(&text).unwrap();
            bring_own(&mut s, &song);
            s
        };
        let path = |name: &str| song.join(name).to_str().unwrap().to_string();

        // A name in the folder means the one there, others stay as they are.
        let s = read("#STEPSTREAMPRESETS:4=RAIN.milk,8=Train,12=;\n");
        assert_eq!(s.preset_at(4.0), Some(path("Rain.milk").as_str()));
        assert_eq!(s.preset_at(8.0), Some("Train"));
        assert_eq!(s.preset_at(12.0), None);

        // Without the tag: one after another, from before the first beat.
        let s = read("");
        assert_eq!(s.preset_at(-50.0), Some(path("fire.MILK").as_str()));
        assert_eq!(s.preset_at(4.1), Some(path("Rain.milk").as_str()));

        let p = named(&path("Rain.milk"), &[], &[]).unwrap();
        assert_eq!((p.rel.as_str(), p.size), ("My Song/Rain.milk", 10));
        assert!(named(&path("gone.milk"), &[], &[]).is_none());
        // Its pictures come first, and its banner isn't one of them.
        let own = song_folder(&path("Rain.milk"));
        assert_eq!(own.as_deref(), Some(song.as_path()));
        let dirs = texture_dirs(&[], own.as_deref());
        assert_eq!(dirs[0], song.join("textures"));
        assert!(!dirs.contains(&song));
        assert!(song_folder("Train").is_none());
    }
}
