use super::{AppConfig, ConfigStore, ConfigWrite, GlassRegion, LiquidShellOptions, RegionGlassOverride};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::mpsc;

const FILE_KIND: &str = "ciallo-glass";
const VERSION: u32 = 1;
const MAX_BYTES: u64 = 1024 * 1024;

// Only the material tab travels with this file. Keep preset IDs and the
// underlying custom values, not the flattened parameters used for rendering.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct GlassFile {
    format: String,
    version: u32,
    frosted_panels: bool,
    liquid_glass_shells: bool,
    liquid_shell: LiquidShellOptions,
    region_glass: BTreeMap<GlassRegion, RegionGlassOverride>,
    liquid_controls: bool,
    liquid_glass_controls: bool,
}

impl GlassFile {
    pub(crate) fn capture(cfg: &AppConfig) -> Self {
        Self {
            format: FILE_KIND.into(),
            version: VERSION,
            frosted_panels: cfg.frosted_panels,
            liquid_glass_shells: cfg.liquid_glass_shells,
            liquid_shell: cfg.liquid_shell,
            region_glass: cfg.region_glass.clone(),
            liquid_controls: cfg.liquid_controls,
            liquid_glass_controls: cfg.liquid_glass_controls,
        }
    }

    pub(super) fn apply(&self, cfg: &mut AppConfig) {
        cfg.frosted_panels = self.frosted_panels;
        cfg.liquid_glass_shells = self.liquid_glass_shells;
        cfg.liquid_shell = self.liquid_shell;
        cfg.region_glass.clone_from(&self.region_glass);
        cfg.liquid_controls = self.liquid_controls;
        cfg.liquid_glass_controls = self.liquid_glass_controls;
        // Import and restart must activate the same profiles for old material files.
        cfg.upgrade_classic_glass();
    }

    pub(crate) fn read(path: &Path) -> Result<Self, String> {
        let mut bytes = Vec::new();
        File::open(path).and_then(|file| file.take(MAX_BYTES + 1).read_to_end(&mut bytes))
            .map_err(|e| format!("无法读取文件。{e}"))?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err("玻璃参数文件不能超过 1 MB。".into());
        }
        let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
        let mut raw: Value = serde_json::from_slice(bytes).map_err(|_| "文件不是有效的 JSON。")?;
        if raw["format"] != FILE_KIND {
            return Err("请选择从 Ciallo 材质页导出的玻璃参数文件。".into());
        }
        if raw["version"] != VERSION {
            return Err("当前版本不支持这个玻璃参数文件，请检查 Ciallo 版本。".into());
        }
        let file: Self = serde_json::from_slice(bytes).map_err(|_| "玻璃参数缺失或格式有误。")?;
        normalize_material_keys(&mut raw);
        // AppConfig deliberately defaults old or incomplete settings. A portable
        // file must never silently reset a missing slider or ignore an unknown field.
        if serde_json::to_value(&file).map_err(|e| e.to_string())? != raw {
            return Err("玻璃参数不完整，或包含无法识别的设置。".into());
        }
        if !valid_amounts(&raw) {
            return Err("玻璃参数的强度必须在 0 到 100 之间。".into());
        }
        Ok(file)
    }

    pub(crate) fn write(&self, path: &Path, config: &Path) -> Result<(), String> {
        if !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("json")) {
            return Err("请使用 .json 文件扩展名。".into());
        }
        if path == config || fs::canonicalize(path).is_ok_and(|p| fs::canonicalize(config).as_ref().ok() == Some(&p)) {
            return Err("不能覆盖正在使用的应用配置，请换一个文件名。".into());
        }
        // Write beside the destination so a failed export leaves the old copy intact.
        let temp = path.with_extension(format!("json.{}.tmp", std::process::id()));
        let mut output = OpenOptions::new().write(true).create_new(true).open(&temp)
            .map_err(|e| format!("无法创建参数文件。{e}"))?;
        let result = (|| -> io::Result<()> {
            output.write_all(&serde_json::to_vec_pretty(self)?)?;
            output.sync_all()?;
            drop(output);
            fs::rename(&temp, path)
        })();
        result.map_err(|e| {
            let _ = fs::remove_file(temp);
            format!("无法保存玻璃参数。{e}")
        })
    }
}

// Canonicalize only v1 aliases, after typed deserialization has rejected
// duplicate keys. Unknown and missing parameters still fail the strict check.
fn normalize_material_keys(raw: &mut Value) {
    fn normalize_shell(profile: &mut Value) {
        let Some(shell) = profile.get_mut("liquidShell").and_then(Value::as_object_mut) else { return };
        if shell.get("style").and_then(Value::as_str) == Some("ios27") {
            shell.insert("style".into(), "liquidglass".into());
        }
        for (old, new) in [
            ("ios27Preset", "liquidglassPreset"),
            ("ios27", "liquidglass"),
            ("ios27Appearance", "liquidglassAppearance"),
        ] {
            if let Some(value) = shell.remove(old) { shell.insert(new.into(), value); }
        }
    }
    normalize_shell(raw);
    if let Some(regions) = raw.get_mut("regionGlass").and_then(Value::as_object_mut) {
        for profile in regions.values_mut() {
            if profile["material"] == "ios27Glass" { profile["material"] = "liquidglass".into(); }
            normalize_shell(profile);
        }
    }
}

fn valid_amounts(value: &Value) -> bool {
    match value {
        Value::Object(fields) => fields.iter().all(|(name, child)| {
            if name == "amount" { child.as_u64().is_some_and(|v| v <= 100) } else { valid_amounts(child) }
        }),
        _ => true,
    }
}

impl ConfigStore {
    pub(crate) fn import_glass(&mut self, file: GlassFile) -> io::Result<()> {
        let (reply, result) = mpsc::channel();
        let stopped = |_| io::Error::other("配置写入服务不可用");
        self.writer.sender.send(ConfigWrite::Glass(Box::new(file.clone()), reply)).map_err(stopped)?;
        result.recv().map_err(|_| io::Error::other("配置写入服务不可用"))??;
        file.apply(&mut self.cfg);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AppConfig, ConfigStore, DataPaths, GlassRegion, LiquidGlassPreset, ShellMaterial};
    use std::path::PathBuf;

    fn fixture(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ciallo-glass-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn glass_file_keeps_dormant_regions_and_matches_startup_migration() {
        let mut source = example();
        let before = source.glass_config();
        source.set_shell_material(ShellMaterial::DarkGlass);
        let mut imported = AppConfig::default();
        GlassFile::capture(&source).apply(&mut imported);
        assert_eq!(imported.region_glass, source.region_glass);
        assert_eq!(imported.glass_for(GlassRegion::NotificationCard), imported.global_glass());
        imported.set_shell_material(ShellMaterial::LiquidGlass);
        assert_eq!(imported.glass_config(), before);

        source.set_shell_material(ShellMaterial::Legacy);
        source.copy_global_glass(GlassRegion::SideIsland);
        GlassFile::capture(&source).apply(&mut imported);
        assert!(source.upgrade_classic_glass());
        assert_eq!(imported.glass_config(), source.glass_config());
        assert_eq!(imported.region_glass, source.region_glass);
        assert!(!imported.upgrade_classic_glass());
    }

    #[test]
    fn legacy_parameters_import_and_export_under_the_new_name() {
        let dir = fixture("legacy");
        let path = dir.join("previous.json");
        let current = serde_json::to_string(&GlassFile::capture(&example())).unwrap();
        let legacy = current.replace("\"material\":\"liquidglass\"", "\"material\":\"ios27Glass\"")
            .replace("liquidglass", "ios27");
        std::fs::write(&path, &legacy).unwrap();
        let imported = GlassFile::read(&path).unwrap();
        let saved = serde_json::to_value(imported).unwrap();
        assert_eq!(saved["liquidShell"]["style"], "liquidglass");
        assert_eq!(saved["liquidShell"]["liquidglassPreset"], "prism");
        assert_eq!(saved["liquidShell"]["liquidglassAppearance"]["tooltip"]["blur"]["amount"], 71);
        let region = &saved["regionGlass"]["notificationCard"];
        assert_eq!(region["material"], "liquidglass");
        assert_eq!(region["liquidShell"]["liquidglass"]["bevelGlint"]["amount"], 87);
        assert!(!saved.to_string().contains("ios27"));
        let mut extra: Value = serde_json::from_str(&legacy).unwrap();
        extra["liquidShell"]["unknownControl"] = true.into();
        std::fs::write(&path, extra.to_string()).unwrap();
        assert!(GlassFile::read(&path).is_err());
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn old_and_new_material_keys_never_select_the_wrong_style() {
        let key = |value: &str| serde_json::from_value::<ShellMaterial>(value.into()).unwrap();
        assert_ne!(key("liquidGlass"), key("ios27Glass"));
        assert_eq!(key("ios27Glass"), key("liquidglass"));
        assert_eq!(serde_json::to_value(key("ios27Glass")).unwrap(), "liquidglass");
        let cfg: AppConfig = serde_json::from_value(serde_json::json!({
            "frostedPanels": true, "liquidGlassShells": true,
            "liquidShell": {"style": "ios27", "ios27": {"outline":{"amount":42,"enabled":true}}}
        })).unwrap();
        assert_eq!(cfg.shell_material(), key("liquidglass"));
        assert_eq!(serde_json::to_value(cfg).unwrap()["liquidShell"]["liquidglass"]["outline"]["amount"], 42);
    }

    fn example() -> AppConfig {
        let mut cfg = AppConfig::default();
        cfg.set_shell_material(ShellMaterial::LiquidGlass);
        cfg.liquid_shell.liquidglass_preset = Some(LiquidGlassPreset::Prism);
        cfg.liquid_shell.liquidglass_appearance.tooltip.blur.amount = 71;
        cfg.liquid_controls = true;
        cfg.liquid_glass_controls = true;
        cfg.copy_global_glass(GlassRegion::NotificationCard);
        let region = cfg.region_glass.get_mut(&GlassRegion::NotificationCard).unwrap();
        region.liquid_shell.liquidglass_preset = None;
        region.liquid_shell.liquidglass.bevel_glint.amount = 87;
        region.liquid_shell.liquidglass.bevel_glint.enabled = false;
        cfg.translation_email = Some("private@example.org".into());
        cfg
    }

    #[test]
    fn glass_file_round_trip_restores_only_material_settings_and_persists() {
        let dir = fixture("round-trip");
        let path = dir.join("我的玻璃 参数.json");
        let source = example();
        let mut store = ConfigStore::load_from(DataPaths::for_program(dir.clone(), None));
        store.cfg.dnd = true;
        store.cfg.copy_global_glass(GlassRegion::WorkspacePanel);
        store.save();
        let mut expected = store.cfg.clone();
        expected.set_shell_material(ShellMaterial::LiquidGlass);
        expected.liquid_shell = source.liquid_shell;
        expected.region_glass = source.region_glass.clone();
        expected.liquid_controls = true;
        expected.liquid_glass_controls = true;
        GlassFile::capture(&source).write(&path, &store.paths.native_config).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        for private in ["private@example.org", "translationEmail", "mail", "plugins", "dnd", "shortcuts"] {
            assert!(!text.contains(private), "{private}");
        }
        let file = GlassFile::read(&path).unwrap();
        store.import_glass(file).unwrap();
        let reloaded = ConfigStore::load_from(DataPaths::for_program(dir.clone(), None));
        for got in [&store.cfg, &reloaded.cfg] {
            assert_eq!(serde_json::to_value(got).unwrap(), serde_json::to_value(&expected).unwrap());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn glass_file_rejects_wrong_kind_version_missing_values_and_bad_amounts() {
        let dir = fixture("invalid");
        let path = dir.join("invalid.json");
        let good = serde_json::to_value(GlassFile::capture(&example())).unwrap();
        let mut version = good.clone();
        version["version"] = 99.into();
        let mut excessive = good.clone();
        excessive["regionGlass"]["notificationCard"]["liquidShell"]["liquidglass"]["bevelGlint"]["amount"] = 101.into();
        let mut incomplete = good.clone();
        incomplete["liquidShell"] = serde_json::json!({});
        let mut extra = good.clone();
        extra["mail"] = serde_json::json!([]);
        for value in [version, excessive, incomplete, extra, serde_json::to_value(example()).unwrap()] {
            std::fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
            assert!(GlassFile::read(&path).is_err());
        }
        std::fs::write(&path, b"{").unwrap();
        assert!(GlassFile::read(&path).is_err());
        std::fs::write(&path, vec![b' '; 1_048_577]).unwrap();
        assert!(GlassFile::read(&path).is_err());
        assert!(GlassFile::capture(&example()).write(&path, &path).is_err());
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 1_048_577);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn glass_file_failed_persistence_keeps_previous_material() {
        let dir = fixture("failed-write");
        let paths = DataPaths::for_program(dir.clone(), None);
        std::fs::create_dir_all(&paths.native_config).unwrap();
        let mut store = ConfigStore::load_from(paths);
        let before = store.cfg.glass_config();
        assert!(store.import_glass(GlassFile::capture(&example())).is_err());
        assert_eq!(store.cfg.glass_config(), before);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
