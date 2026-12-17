//! Phase-one ratchet for application-owned UI. A missing budget means zero.
//! Limits apply per file, function and category. Drop the old allowance when a
//! method migrates. New files and new methods need no entry in the baseline.
use proc_macro2::{Delimiter, Span, TokenStream, TokenTree};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use syn::visit::{self, Visit};
use syn::{Attribute, ExprMethodCall, ImplItemFn, ItemFn, ItemMod, Macro, Path as RustPath};

const BASELINE: &str = include_str!("design_baseline.tsv");
// Register migrated files here so an updated baseline cannot reintroduce debt.
const LOCKED_FILES: &[&str] = &[
    "src/design/roles.rs", "src/ui.rs", "src/account_quota_view.rs", "src/activity_sources.rs",
    "src/archipelago/layout.rs", "src/greeting.rs", "src/island_usage_views.rs", "src/island_view.rs",
    "src/island_view/devices.rs", "src/island_view/monitor.rs", "src/island_view/notifications.rs",
    "src/island_view/notifications/agent_body.rs", "src/island_view/todo.rs", "src/island_view/weather.rs",
    "src/mail_rich.rs", "src/music_visuals.rs", "src/selectable_text.rs", "src/settings_view.rs",
    "src/settings_general_view.rs", "src/settings_mail_view.rs", "src/settings_pet_view.rs",
    "src/settings_token_view.rs", "src/settings_weather_view.rs", "src/tasklet_monitor.rs",
    "src/tasklet_view.rs", "src/token_prefs.rs", "src/token_statistics_view.rs",
    "src/weather_icons.rs", "src/window_menu.rs",
];

const KINDS: [&str; 5] = ["color", "text", "material", "implicit", "legacy"];
type Budget = BTreeMap<(String, String), [Vec<usize>; 5]>;

fn test_only(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("test") || (attr.path().is_ident("cfg")
            && attr.parse_args::<syn::Ident>().is_ok_and(|ident| ident == "test"))
    })
}

fn rule(owner: &str, name: &str, call: bool) -> Option<usize> {
    if matches!(owner, "Color" | "colors") && name.bytes().any(|b| b.is_ascii_uppercase())
        && name.bytes().all(|b| b == b'_' || b.is_ascii_uppercase() || b.is_ascii_digit())
    {
        return Some(0);
    }
    if owner == "ShellMaterial" && name.chars().next().is_some_and(char::is_uppercase) {
        return Some(2);
    }
    if !call { return None; }
    match (owner, name) {
        ("", "rgb" | "rgba") | ("colors", "rgb" | "rgba")
        | ("Color", "from_rgb" | "from_argb") => Some(0),
        ("theme", "text_spec") | ("TextSpec", "ui" | "num" | "code" | "resolved_ui" | "resolved_num") => Some(1),
        (_, "is_liquid" | "liquid_glass" | "shell_material" | "current_material") => Some(2),
        (_, "thread_local" | "current_frost" | "with_material" | "with_contrast"
            | "with_shell_render" | "with_live_backdrop" | "with_quota_backdrop" | "with_quota_surface") => Some(3),
        (_, "legacy_ink" | "legacy_text_ink" | "legacy_surface") => Some(4),
        _ => None,
    }
}

struct Scanner<'a> {
    file: &'a str,
    scope: String,
    lines: Vec<&'a str>,
    hits: &'a mut Budget,
}

impl Scanner<'_> {
    fn check(&mut self, owner: &str, name: &str, call: bool, span: Span) {
        let Some(kind) = rule(owner, name, call) else { return };
        self.record(kind, span);
    }

    fn record(&mut self, kind: usize, span: Span) {
        let line = span.start().line;
        // Standalone exception, tied to one source line and one category:
        // design-allow: color artwork's intrinsic sky gradient
        let allowed = line.checked_sub(2).and_then(|i| self.lines.get(i))
            .and_then(|s| s.trim().strip_prefix("// design-allow: "))
            .and_then(|s| s.split_once(' '))
            .is_some_and(|(category, reason)| category == KINDS[kind] && !reason.trim().is_empty());
        if !allowed {
            self.hits.entry((self.file.to_owned(), self.scope.clone())).or_default()[kind].push(line);
        }
    }

    fn use_tree(&mut self, parent: &str, tree: &syn::UseTree) {
        use syn::UseTree::*;
        let (ident, renamed) = match tree {
            // The semantic color module contains roles and resolvers, not legacy token constants.
            Path(p) if parent == "design" && p.ident == "colors" => return,
            Path(p) => return self.use_tree(&p.ident.to_string(), &p.tree),
            Group(g) => {
                for child in &g.items { self.use_tree(parent, child); }
                return;
            }
            Glob(g) => {
                if let Some(kind) = type_namespace(parent) { self.record(kind, g.star_token.span); }
                return;
            }
            Name(n) => (&n.ident, false),
            Rename(r) => (&r.ident, true),
        };
        let name = ident.to_string();
        let alias = if renamed {
            type_namespace(if name == "self" { parent } else { &name })
        } else { None };
        if let Some(kind) = alias.or_else(|| rule(parent, &name, true)) {
            self.record(kind, ident.span());
        }
    }

    fn path(&mut self, path: &RustPath, call: bool) {
        let mut segments = path.segments.iter().rev();
        if let Some(last) = segments.next() {
            let owner = segments.next().map(|s| s.ident.to_string()).unwrap_or_default();
            self.check(&owner, &last.ident.to_string(), call, last.ident.span());
        }
    }

    // Macro input need not parse as Rust expressions (vec!, matches!, etc.).
    // Scan token trees, keeping strings and comments opaque.
    fn macro_tokens(&mut self, ts: TokenStream) {
        let tokens: Vec<_> = ts.into_iter().collect();
        for (i, token) in tokens.iter().enumerate() {
            match token {
                TokenTree::Group(group) => self.macro_tokens(group.stream()),
                TokenTree::Ident(ident) => {
                    let owner = match tokens.get(i.saturating_sub(3)..i) {
                        Some([TokenTree::Ident(owner), TokenTree::Punct(a), TokenTree::Punct(b)])
                            if a.as_char() == ':' && b.as_char() == ':' => owner.to_string(),
                        _ => String::new(),
                    };
                    let call = matches!(tokens.get(i+1), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis);
                    self.check(&owner, &ident.to_string(), call, ident.span());
                }
                _ => {}
            }
        }
    }
}

fn type_namespace(name: &str) -> Option<usize> {
    match name { "Color" | "colors" => Some(0), "TextSpec" => Some(1), "ShellMaterial" => Some(2), _ => None }
}

impl<'ast> Visit<'ast> for Scanner<'_> {
    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        if !test_only(&item.attrs) { self.use_tree("", &item.tree); }
    }
    fn visit_item_type(&mut self, item: &'ast syn::ItemType) {
        if test_only(&item.attrs) { return; }
        if let syn::Type::Path(ty) = &*item.ty {
            if let Some(kind) = ty.path.segments.last().and_then(|s| type_namespace(&s.ident.to_string())) {
                self.record(kind, item.ident.span());
            }
        }
        visit::visit_item_type(self, item);
    }
    fn visit_item_mod(&mut self, item: &'ast ItemMod) {
        if !test_only(&item.attrs) { visit::visit_item_mod(self, item); }
    }
    fn visit_item_fn(&mut self, item: &'ast ItemFn) {
        if !test_only(&item.attrs) {
            let old = std::mem::replace(&mut self.scope, item.sig.ident.to_string());
            visit::visit_item_fn(self, item);
            self.scope = old;
        }
    }
    fn visit_impl_item_fn(&mut self, item: &'ast ImplItemFn) {
        if !test_only(&item.attrs) {
            let old = std::mem::replace(&mut self.scope, item.sig.ident.to_string());
            visit::visit_impl_item_fn(self, item);
            self.scope = old;
        }
    }
    fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
        if !test_only(&item.attrs) { visit::visit_item_impl(self, item); }
    }
    fn visit_attribute(&mut self, _: &'ast Attribute) {}
    fn visit_path(&mut self, path: &'ast RustPath) {
        // Calls are counted here too. Referencing a constructor as a function
        // pointer has the same effect when it is eventually invoked.
        self.path(path, true);
        visit::visit_path(self, path);
    }
    fn visit_expr_call(&mut self, expr: &'ast syn::ExprCall) {
        if let syn::Expr::Path(path) = &*expr.func {
            let mut parts = path.path.segments.iter().rev();
            if let (Some(name), Some(owner)) = (parts.next(), parts.next()) {
                if owner.ident == "Color" && name.ident == "from" &&
                    matches!(expr.args.first(), Some(syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Int(_), .. }))) {
                    self.record(0, name.ident.span());
                }
            }
        }
        visit::visit_expr_call(self, expr);
    }
    fn visit_expr_method_call(&mut self, expr: &'ast ExprMethodCall) {
        if (expr.method == "sized" || expr.method == "with_weight") &&
            matches!(expr.args.first(), Some(syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Int(_) | syn::Lit::Float(_), .. }))) {
            self.record(1, expr.method.span());
        }
        self.check(".", &expr.method.to_string(), true, expr.method.span());
        visit::visit_expr_method_call(self, expr);
    }
    fn visit_macro(&mut self, mac: &'ast Macro) {
        self.path(&mac.path, true);
        self.macro_tokens(mac.tokens.clone());
    }
}

fn audit_file(path: &str, source: &str, hits: &mut Budget) {
    let file = syn::parse_file(source).unwrap_or_else(|e| panic!("{path}: {e}"));
    if !test_only(&file.attrs) {
        Scanner { file: path, scope: "<module>".into(), lines: source.lines().collect(), hits }
            .visit_file(&file);
    }
}

fn platform_file(rel: &str) -> bool {
    ["src/assets/", "src/controls/", "src/graphics/", "src/design/", "src/motion/",
        "src/glass_studio/", "src/preview/", "src/bin/"].iter().any(|prefix| rel.starts_with(prefix))
        || matches!(rel, "src/config.rs" | "src/ui.rs" | "src/primitives.rs" | "src/preview.rs")
        || rel == "src/island_view/foreground_tests.rs"
}

fn list_rust_files(root: &Path, dir: &Path, files: &mut Vec<String>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() { list_rust_files(root, &path, files); }
        else if path.extension().is_some_and(|ext| ext == "rs") {
            files.push(path.strip_prefix(root).unwrap().to_str().unwrap().replace('\\', "/"));
        }
    }
}

fn selected_paths(files: Vec<String>, locked: &[&str]) -> Result<Vec<String>, String> {
    let mut pending: std::collections::BTreeSet<_> = locked.iter().copied().collect();
    let selected = files.into_iter().filter(|f| pending.remove(f.as_str()) || !platform_file(f)).collect();
    if pending.is_empty() { Ok(selected) } else { Err(format!("missing locked source files: {pending:?}")) }
}

fn collect(root: &Path, hits: &mut Budget) {
    let mut paths = Vec::new();
    list_rust_files(root, &root.join("src"), &mut paths);
    for rel in selected_paths(paths, LOCKED_FILES).unwrap() {
        audit_file(&rel, &fs::read_to_string(root.join(&rel)).unwrap(), hits);
    }
}

#[test]
fn locked_paths_override_platform_exclusions_and_must_exist() {
    let platform = "src/controls/example.rs";
    let ui = "src/plugin/dashboard.rs";
    let candidates = || vec![platform.to_owned(), ui.to_owned()];
    assert_eq!(selected_paths(candidates(), &[]).unwrap(), [ui]);
    assert_eq!(selected_paths(candidates(), &[platform]).unwrap(), [platform, ui]);
    assert!(selected_paths(candidates(), &["src/gone.rs"]).unwrap_err().contains("src/gone.rs"));
}

#[test]
fn catches_renamed_types_tokens_and_glob_imports() {
    let mut hits = Budget::new();
    audit_file("src/example.rs", r#"
        use skia_safe::Color as Ink;
        use crate::tokens::colors::{WHITE as snow, BLACK, self as palette};
        use crate::fonts::TextSpec as Size;
        use crate::design::colors::{self as design_colors, ColorRole};
        type Material = crate::config::ShellMaterial;
        use crate::tokens::colors::*;
        use crate::config::ShellMaterial;
    "#, &mut hits);
    assert_eq!(hits.values().next().unwrap().each_ref().map(Vec::len), [5, 1, 1, 0, 0]);
}

#[test]
fn detects_bypasses_without_counting_test_modules_log_strings_or_semantic_calls() {
    let mut hits = Budget::new();
    audit_file("src/sample.rs", r##"
        fn render(ctx: &UiCtx) {
            info!("TextSpec::ui and Color::WHITE"); // colors::rgb(0, 0, 0)
            let _ = ctx.text(TextRole::Primary);
            let _ = colors::rgb(1, 2, 3);
            let _ = vec![Color::WHITE, colors::MINT];
            TextSpec::ui(12., 400, ink);
            theme::text_spec(TextRole::Primary, 12., 500);
            if material.is_liquid() { legacy_ink(ink); }
            with_contrast(true, draw);
            // design-allow: color weather sky artwork
            let _ = colors::rgb(4, 5, 6);
        }
        #[cfg(test)] mod tests { fn fixture() { TextSpec::ui(); Color::BLUE; } }
        #[cfg(test)] impl Helper { fn example() { Color::RED; } }
    "##, &mut hits);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits.values().next().unwrap().each_ref().map(Vec::len), [3, 2, 1, 1, 1]);
}

#[test]
fn literal_packed_color_and_text_overrides_require_a_role() {
    let mut hits = Budget::new();
    audit_file("src/widget.rs", r#"
        fn draw(ctx: UiCtx, document_size: f32, pixels: Color4f) {
            let _ = Color::from(0xffaabbcc);
            let _ = Color::from(pixels);
            ctx.text(role, ink).sized(42.0).with_weight(900);
            ctx.text(role, ink).sized(document_size).emphasized(true);
        }
    "#, &mut hits);
    assert_eq!(hits.values().next().unwrap().each_ref().map(Vec::len), [1, 2, 0, 0, 0]);
}

#[test]
fn business_code_stays_within_its_design_baseline() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut hits = Budget::new();
    collect(root, &mut hits);

    let mut budgets = BTreeMap::new();
    for row in BASELINE.lines().filter(|line| !line.starts_with('#') && !line.trim().is_empty()) {
        let fields: Vec<_> = row.split_whitespace().collect();
        assert_eq!(fields.len(), 7, "invalid design baseline row: {row}");
        assert!(!LOCKED_FILES.contains(&fields[0]), "locked file has a baseline: {}", fields[0]);
        let counts: [usize; 5] = std::array::from_fn(|i| fields[i+2].parse().unwrap());
        assert!(budgets.insert((fields[0].to_owned(), fields[1].to_owned()), counts).is_none(),
            "duplicate design baseline row: {row}");
    }
    let mut errors = Vec::new();
    for ((file, scope), found) in hits {
        let allowed = budgets.remove(&(file.clone(), scope.clone())).unwrap_or_default();
        for (i, lines) in found.iter().enumerate() {
            if lines.len() > allowed[i] {
                errors.push(format!("{file}::{scope}: {} budget {}, found {} at lines {lines:?}",
                    KINDS[i], allowed[i], lines.len()));
            } else if lines.len() < allowed[i] {
                errors.push(format!("{file}::{scope}: reduce {} baseline from {} to {}",
                    KINDS[i], allowed[i], lines.len()));
            }
        }
    }
    for ((file, scope), _) in budgets {
        errors.push(format!("remove migrated design baseline row: {file}::{scope}"));
    }
    assert!(errors.is_empty(), "Design guard:\n{}", errors.join("\n"));
}

// Rust checks exhaustiveness when every arm names a variant. Keep the canonical
// selectors in that form so adding a material or role always needs a decision.
fn variant_owner(pat: &syn::Pat) -> Option<&syn::Ident> {
    let path = match pat {
        syn::Pat::Path(p) => &p.path,
        syn::Pat::TupleStruct(p) => &p.path,
        syn::Pat::Struct(p) => &p.path,
        syn::Pat::Or(p) => {
            let first = variant_owner(p.cases.first()?)?;
            return p.cases.iter().all(|p| variant_owner(p) == Some(first)).then_some(first);
        }
        _ => return None,
    };
    path.segments.iter().rev().nth(1).map(|s| &s.ident)
}

struct DispatchGuard<'a> {
    path: &'a str,
    domains: &'a [&'a str],
    found: std::collections::BTreeSet<String>,
}

impl<'ast> Visit<'ast> for DispatchGuard<'_> {
    fn visit_item_mod(&mut self, item: &'ast ItemMod) {
        if !test_only(&item.attrs) { visit::visit_item_mod(self, item); }
    }

    fn visit_expr_match(&mut self, expr: &'ast syn::ExprMatch) {
        if let Some(domain) = expr.arms.iter().filter_map(|arm| variant_owner(&arm.pat))
            .find(|ident| self.domains.iter().any(|name| *ident == *name))
        {
            for arm in &expr.arms {
                assert!(variant_owner(&arm.pat) == Some(domain),
                    "{}:{}: name the {domain} variant explicitly; a catch-all hides new roles",
                    self.path, arm.fat_arrow_token.spans[0].start().line);
            }
            self.found.insert(domain.to_string());
        }
        visit::visit_expr_match(self, expr);
    }
}

#[test]
fn materials_and_roles_keep_exhaustive_dispatch() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for (path, domains) in [
        ("src/design/material/mod.rs", &["ShellMaterial"][..]),
        ("src/design/colors.rs", &["ColorRole"][..]),
        ("src/design/motion.rs", &["MotionRole"][..]),
        ("src/design/text.rs", &["TextScale"][..]),
        ("src/design/region.rs", &["Region"][..]),
        ("src/design/palette.rs", &["TextRole", "SurfaceRole", "ButtonRole", "AccentRole"][..]),
    ] {
        let source = fs::read_to_string(root.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
        let mut guard = DispatchGuard { path, domains, found: Default::default() };
        guard.visit_file(&syn::parse_file(&source).unwrap());
        for &domain in domains {
            assert!(guard.found.contains(domain), "{path}: missing exhaustive {domain} selector");
        }
    }
}
