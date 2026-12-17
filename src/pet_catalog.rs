use crate::pet_sprite::Sheet;
use serde::Deserialize;
use skia_safe::Image;
use std::{cell::OnceCell, fs, path::{Component, Path, PathBuf}};

pub const GALLERY: &str = "https://codex-pets.net/";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Metadata {
    id: String,
    display_name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    author: String,
    #[serde(default = "version")]
    sprite_version_number: u8,
    #[serde(default = "sprite_path")]
    spritesheet_path: PathBuf,
}

fn version() -> u8 { 2 }
fn sprite_path() -> PathBuf { PathBuf::from("spritesheet.webp") }

pub struct Pet {
    pub id: String,
    pub name: String,
    pub description: String,
    pub author: String,
    pub version: u8,
    file: PathBuf,
    thumbnail: OnceCell<Option<Image>>,
}

impl Pet {
    fn from_directory(directory: &Path) -> Option<Self> {
        let meta: Metadata = serde_json::from_slice(&fs::read(directory.join("pet.json")).ok()?).ok()?;
        if meta.id.is_empty() || meta.display_name.is_empty() || !matches!(meta.sprite_version_number, 1 | 2)
            || !meta.spritesheet_path.components().all(|part| matches!(part, Component::Normal(_))) {
            return None;
        }
        let file = directory.join(meta.spritesheet_path);
        if !file.is_file() { return None; }
        Some(Self { id: meta.id, name: meta.display_name, description: meta.description,
            author: meta.author, version: meta.sprite_version_number, file, thumbnail: OnceCell::new() })
    }

    pub fn sheet(&self) -> Option<Sheet> { Sheet::load(&self.file, self.version) }

    pub fn thumbnail(&self) -> Option<&Image> {
        self.thumbnail.get_or_init(|| self.sheet()?.thumbnail()).as_ref()
    }
}

pub struct Catalog {
    pub directory: PathBuf,
    pub pets: Vec<Pet>,
    bundled: Option<PathBuf>,
}

impl Catalog {
    #[cfg(test)]
    fn new(directory: PathBuf) -> Self {
        Self::with_bundled(directory, None)
    }

    pub fn with_bundled(directory: PathBuf, bundled: Option<PathBuf>) -> Self {
        let mut catalog = Self { directory, pets: Vec::new(), bundled };
        catalog.refresh();
        catalog
    }

    pub fn refresh(&mut self) {
        let mut pets = Vec::new();
        for directory in std::iter::once(&self.directory).chain(self.bundled.as_ref()) {
            let mut entries = fs::read_dir(directory).into_iter().flatten().filter_map(Result::ok)
                .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                .filter_map(|entry| Pet::from_directory(&entry.path())).collect::<Vec<_>>();
            entries.sort_by(|a, b| a.file.cmp(&b.file));
            pets.extend(entries);
        }
        pets.sort_by(|a, b| a.id.cmp(&b.id));
        pets.dedup_by(|a, b| a.id == b.id);
        self.pets = pets;
    }

    pub fn get(&self, id: &str) -> Option<&Pet> { self.pets.iter().find(|pet| pet.id == id) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires the optional third-party pet atlas, not included in this distribution"]
    fn user_pet_directory_precedes_bundled_assets_and_missing_directories_are_empty() {
        let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("distribution/pets");
        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let import = std::env::temp_dir().join(format!("ciallo-pet-import-{}-{nonce}", std::process::id()));
        let installed = import.join("claude-chan");
        let mut catalog = Catalog::with_bundled(import.clone(), Some(shipped.clone()));
        assert_eq!(catalog.get("claude-chan").unwrap().file, shipped.join("claude-chan/spritesheet.webp"));

        fs::create_dir_all(&installed).unwrap();
        for file in ["pet.json", "spritesheet.webp"] {
            fs::copy(shipped.join("claude-chan").join(file), installed.join(file)).unwrap();
        }
        catalog.refresh();
        assert_eq!(catalog.pets.len(), 1);
        let pet = catalog.get("claude-chan").unwrap();
        assert_eq!(pet.file, installed.join("spritesheet.webp"));
        assert_eq!(pet.version, 2);
        let thumb = pet.thumbnail().expect("decode the imported v2 sprite atlas");
        assert_eq!((thumb.width(), thumb.height()), (88, 88));
        assert!(Pet::from_directory(&import).is_none());
        fs::remove_file(installed.join("pet.json")).unwrap();
        fs::remove_file(installed.join("spritesheet.webp")).unwrap();
        fs::remove_dir(&installed).unwrap();
        fs::remove_dir(&import).unwrap();
        assert!(Catalog::new(import).pets.is_empty());
        catalog.refresh();
        assert_eq!(catalog.get("claude-chan").unwrap().file, shipped.join("claude-chan/spritesheet.webp"));
    }

    #[test]
    #[ignore = "requires the optional third-party pet atlas, not included in this distribution"]
    fn checkout_atlases_decode_as_v2_including_any_migrated_pets() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let migrated = root.join("native-data/pets");
        let catalog = Catalog::with_bundled(migrated.clone(), Some(root.join("distribution/pets")));
        let mut ids = vec!["claude-chan"];
        for id in ["gpt-maiden-refined", "inaba-meguru-pixel", "inaba-meguru-v4"] {
            if migrated.join(id).is_dir() { ids.push(id); }
        }
        for id in ids {
            let pet = catalog.get(id).expect(id);
            assert_eq!(pet.version, 2);
            let image = pet.sheet().expect(id).image;
            assert_eq!((image.width(), image.height()), (1536, 2288));
            assert_eq!(pet.thumbnail().expect(id).width(), 88);
        }
    }

    #[test]
    #[ignore = "requires the optional third-party pet atlas, not included in this distribution"]
    fn public_payload_has_only_the_bundled_claude_pet() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let user = root.join("distribution/absent-user-pets");
        let catalog = Catalog::with_bundled(user, Some(root.join("distribution/pets")));
        assert_eq!(catalog.pets.len(), 1);
        let claude = catalog.get("claude-chan").unwrap();
        assert_eq!(claude.name, "Claude小姐");
        assert!(claude.thumbnail().is_some());
    }
}
