use serde::Deserialize;
use std::{fs, io::Read, path::{Path, PathBuf}};

#[derive(Deserialize)]
struct Manifest {
    id: String,
    name: String,
    #[serde(default)]
    description: String,
}

#[derive(Deserialize)]
struct Snapshot {
    status: String,
}

pub struct UserPlugin {
    pub id: String,
    pub name: String,
    pub summary: String,
}

pub struct UserPlugins {
    pub directory: PathBuf,
    pub entries: Vec<UserPlugin>,
}

impl UserPlugins {
    pub fn new(directory: PathBuf) -> Self {
        let mut plugins = Self { directory, entries: Vec::new() };
        plugins.refresh();
        plugins
    }

    pub fn refresh(&mut self) {
        let mut entries = fs::read_dir(&self.directory).into_iter().flatten().filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .filter_map(|entry| read_plugin(&entry.path()))
            .collect::<Vec<_>>();
        entries.sort_by(|first, second| first.id.cmp(&second.id));
        self.entries = entries;
    }
}

fn read_plugin(path: &Path) -> Option<UserPlugin> {
    let manifest: Manifest = read_json(&path.join("plugin.json"))?;
    if path.file_name()?.to_str()? != manifest.id || manifest.id.is_empty() || manifest.id.len() > 64
        || !manifest.id.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-') {
        return None;
    }
    let name = line(&manifest.name, 64);
    if name.is_empty() { return None; }
    let summary = read_json::<Snapshot>(&path.join("snapshot.json"))
        .map(|snapshot| line(&snapshot.status, 180)).filter(|status| !status.is_empty())
        .unwrap_or_else(|| line(&manifest.description, 180));
    Some(UserPlugin { id: manifest.id, name, summary })
}

fn line(value: &str, max: usize) -> String {
    value.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("").chars().take(max).collect()
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    const LIMIT: u64 = 16_384;
    let mut input = fs::File::open(path).ok()?.take(LIMIT + 1);
    let mut bytes = Vec::new();
    input.read_to_end(&mut bytes).ok()?;
    if bytes.len() > LIMIT as usize { return None; }
    serde_json::from_slice(&bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_catalog_reads_only_plugins_in_its_own_folder() {
        let root = std::env::temp_dir().join(format!("ciallo-plugin-catalog-{}", std::process::id()));
        let plugins = root.join("profile/Plugins");
        let sample = plugins.join("sample-clock");
        let built_in = root.join("program/builtin-plugins/other-clock");
        fs::create_dir_all(&sample).unwrap();
        fs::create_dir_all(&built_in).unwrap();
        fs::write(sample.join("plugin.json"), r#"{"id":"sample-clock","name":"Clock","description":"Ready"}"#).unwrap();
        fs::write(sample.join("snapshot.json"), r#"{"status":"Updated"}"#).unwrap();
        fs::write(built_in.join("plugin.json"), r#"{"id":"other-clock","name":"Other"}"#).unwrap();
        let catalog = UserPlugins::new(plugins);
        assert_eq!(catalog.entries.len(), 1);
        assert_eq!(catalog.entries[0].summary, "Updated");
        fs::remove_file(sample.join("snapshot.json")).unwrap();
        fs::remove_file(sample.join("plugin.json")).unwrap();
        fs::remove_file(built_in.join("plugin.json")).unwrap();
        for dir in [sample, catalog.directory, root.join("profile"), built_in, root.join("program/builtin-plugins"),
            root.join("program"), root] {
            fs::remove_dir(dir).unwrap();
        }
    }
}
