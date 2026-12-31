use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::path::{Component, Path, PathBuf};

pub const DEFAULT_IGNORED_DIRS: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    ".idea",
    ".vscode",
    "__pycache__",
    "dist",
    "build",
];

const MAX_TEXT_FILE_BYTES: u64 = 10 * 1024 * 1024;
const BINARY_SNIFF_BYTES: usize = 8 * 1024;

#[derive(Debug, Clone)]
pub struct FileNode {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub children: Vec<FileNode>,
}

#[derive(Debug, Default)]
pub struct FileTree {
    pub root: Option<PathBuf>,
    pub nodes: Vec<FileNode>,
    pub expanded: HashSet<PathBuf>,
    pub selected: Option<PathBuf>,
    pub show_hidden: bool,
    pub filter: String,
}

impl FileTree {
    pub fn open_folder(&mut self, root: PathBuf) -> Result<(), String> {
        let canonical = validate_and_canonicalize_root(&root)?;
        let nodes = scan_root(&canonical, self.show_hidden)?;

        self.root = Some(canonical);
        self.nodes = nodes;
        self.expanded.clear();
        self.selected = None;
        self.filter.clear();
        Ok(())
    }

    pub fn refresh(&mut self) -> Result<(), String> {
        let Some(root) = self.root.clone() else {
            return Ok(());
        };
        if !root.exists() || !root.is_dir() {
            return Err(format!("Folder does not exist or is not a directory: {}", root.display()));
        }

        self.nodes = scan_root(&root, self.show_hidden)?;
        self.expanded.retain(|path| path.is_dir());
        if self
            .selected
            .as_ref()
            .is_some_and(|path| path.symlink_metadata().is_err())
        {
            self.selected = None;
        }
        Ok(())
    }

    pub fn root_name(&self) -> Option<String> {
        self.root.as_ref().map(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_string_lossy().into_owned())
        })
    }

    pub fn toggle_dir(&mut self, path: &Path) {
        if !self.expanded.remove(path) {
            self.expanded.insert(path.to_path_buf());
        }
    }

    pub fn expand_ancestors(&mut self, path: &Path) {
        let Some(root) = self.root.as_deref() else {
            return;
        };
        if !path.starts_with(root) {
            return;
        }

        let mut current = path.parent();
        while let Some(dir) = current {
            if dir == root || !dir.starts_with(root) {
                break;
            }
            self.expanded.insert(dir.to_path_buf());
            current = dir.parent();
        }
    }

    pub fn target_dir_for_creation(&self) -> Option<PathBuf> {
        if let Some(selected) = &self.selected {
            if selected.is_dir() {
                return Some(selected.clone());
            }
            if selected.is_file() {
                return selected
                    .parent()
                    .map(Path::to_path_buf)
                    .or_else(|| self.root.clone());
            }
        }
        self.root.clone()
    }

    pub fn relative_display(&self, path: &Path) -> String {
        if let Some(root) = &self.root {
            if let Ok(rel) = path.strip_prefix(root) {
                let parts: Vec<String> = rel
                    .components()
                    .map(|comp| comp.as_os_str().to_string_lossy().into_owned())
                    .collect();
                if parts.is_empty() {
                    return ".".to_string();
                }
                return parts.join("/");
            }
        }
        path.display().to_string()
    }

    pub fn node_matches_filter(node: &FileNode, query_lower: &str) -> bool {
        if query_lower.is_empty() {
            return true;
        }
        if node.name.to_lowercase().contains(query_lower) {
            return true;
        }
        node.is_dir
            && node
                .children
                .iter()
                .any(|child| Self::node_matches_filter(child, query_lower))
    }
}

pub fn create_file(parent_dir: &Path, relative_name: &str) -> Result<PathBuf, String> {
    let rel_path = validate_relative_path(relative_name, false)?;
    let target = parent_dir.join(rel_path);
    if target.symlink_metadata().is_ok() {
        return Err(format!("Already exists: {}", target.display()));
    }
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("Failed to create directory '{}': {err}", parent.display()))?;
        }
    }
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&target)
        .map_err(|err| format!("Failed to create file '{}': {err}", target.display()))?;
    Ok(target)
}

pub fn create_dir(parent_dir: &Path, relative_name: &str) -> Result<PathBuf, String> {
    let rel_path = validate_relative_path(relative_name, true)?;
    let target = parent_dir.join(rel_path);
    if target.symlink_metadata().is_ok() {
        return Err(format!("Already exists: {}", target.display()));
    }
    fs::create_dir_all(&target)
        .map_err(|err| format!("Failed to create directory '{}': {err}", target.display()))?;
    Ok(target)
}

pub fn rename_entry(old_path: &Path, new_name: &str) -> Result<PathBuf, String> {
    let trimmed = new_name.trim();
    if trimmed.is_empty() {
        return Err("Name cannot be empty.".to_string());
    }
    if trimmed.contains('/') || trimmed.contains('\\') || trimmed.contains('\0') {
        return Err("New name cannot contain path separators.".to_string());
    }
    if trimmed == "." || trimmed == ".." {
        return Err("Invalid name.".to_string());
    }
    if old_path.symlink_metadata().is_err() {
        return Err(format!("Path does not exist: {}", old_path.display()));
    }

    let parent = old_path
        .parent()
        .ok_or_else(|| "Cannot rename root path.".to_string())?;
    let new_path = parent.join(trimmed);

    if old_path.file_name().is_some_and(|name| name == trimmed) {
        return Ok(old_path.to_path_buf());
    }

    let is_case_only = old_path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case(trimmed));

    if old_path != new_path
        && new_path.symlink_metadata().is_ok()
        && !(is_case_only && is_same_entry(old_path, &new_path))
    {
        return Err(format!("Target already exists: {trimmed}"));
    }

    fs::rename(old_path, &new_path).map_err(|err| {
        format!(
            "Failed to rename '{}' to '{}': {err}",
            old_path.display(),
            new_path.display()
        )
    })?;
    Ok(new_path)
}

pub fn delete_entry(path: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty() || path.parent().is_none() || path.file_name().is_none() {
        return Err(format!("Refusing to delete protected path: {}", path.display()));
    }

    let meta = fs::symlink_metadata(path)
        .map_err(|err| format!("Failed to inspect '{}': {err}", path.display()))?;
    let file_type = meta.file_type();
    if file_type.is_dir() && !file_type.is_symlink() {
        fs::remove_dir_all(path)
            .map_err(|err| format!("Failed to delete directory '{}': {err}", path.display()))?;
    } else {
        fs::remove_file(path)
            .map_err(|err| format!("Failed to delete '{}': {err}", path.display()))?;
    }
    Ok(())
}

pub fn read_text_file(path: &Path) -> Result<(String, bool), String> {
    let meta = fs::metadata(path)
        .map_err(|err| format!("Failed to read metadata for '{}': {err}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("Not a file: {}", path.display()));
    }
    if meta.len() > MAX_TEXT_FILE_BYTES {
        return Err(format!(
            "File is too large ({} bytes; max 10 MB): {}",
            meta.len(),
            path.display()
        ));
    }

    let bytes =
        fs::read(path).map_err(|err| format!("Failed to read '{}': {err}", path.display()))?;
    if bytes.len() as u64 > MAX_TEXT_FILE_BYTES {
        return Err(format!(
            "File is too large ({} bytes; max 10 MB): {}",
            bytes.len(),
            path.display()
        ));
    }

    let sniff_len = bytes.len().min(BINARY_SNIFF_BYTES);
    if bytes[..sniff_len].contains(&0) {
        return Err(format!("Binary files are not supported: {}", path.display()));
    }

    let raw = String::from_utf8(bytes)
        .map_err(|_| format!("File is not valid UTF-8 text: {}", path.display()))?;
    let was_crlf = raw.contains("\r\n");
    let normalized = if was_crlf {
        raw.replace("\r\n", "\n")
    } else {
        raw
    };
    Ok((normalized, was_crlf))
}

pub fn write_text_file(path: &Path, content: &str, crlf: bool) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("Failed to create directory '{}': {err}", parent.display()))?;
        }
    }

    let owned_crlf;
    let bytes = if crlf {
        owned_crlf = to_crlf(content);
        owned_crlf.as_bytes()
    } else {
        content.as_bytes()
    };

    fs::write(path, bytes).map_err(|err| format!("Failed to write '{}': {err}", path.display()))
}

fn validate_and_canonicalize_root(root: &Path) -> Result<PathBuf, String> {
    if !root.exists() {
        return Err(format!("Folder does not exist: {}", root.display()));
    }
    if !root.is_dir() {
        return Err(format!("Path is not a directory: {}", root.display()));
    }
    Ok(fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf()))
}

fn scan_root(root: &Path, show_hidden: bool) -> Result<Vec<FileNode>, String> {
    let entries = fs::read_dir(root)
        .map_err(|err| format!("Failed to read directory '{}': {err}", root.display()))?;
    Ok(collect_entries(entries, show_hidden))
}

fn scan_subdir(dir: &Path, show_hidden: bool) -> Vec<FileNode> {
    match fs::read_dir(dir) {
        Ok(entries) => collect_entries(entries, show_hidden),
        Err(_) => Vec::new(),
    }
}

fn collect_entries(entries: fs::ReadDir, show_hidden: bool) -> Vec<FileNode> {
    let mut nodes = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !show_hidden && name.starts_with('.') {
            continue;
        }

        let path = entry.path();
        let file_type = entry.file_type().ok();
        let is_symlink = file_type.as_ref().is_some_and(|ft| ft.is_symlink());
        let is_dir =
            file_type.as_ref().is_some_and(|ft| ft.is_dir()) || (is_symlink && path.is_dir());

        if !show_hidden && is_dir && DEFAULT_IGNORED_DIRS.contains(&name.as_str()) {
            continue;
        }

        let children = if is_dir && !is_symlink {
            scan_subdir(&path, show_hidden)
        } else {
            Vec::new()
        };

        nodes.push(FileNode {
            name,
            path,
            is_dir,
            children,
        });
    }

    nodes.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    nodes
}

fn validate_relative_path(raw: &str, allow_trailing_sep: bool) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Name cannot be empty.".to_string());
    }
    if trimmed.contains('\0') {
        return Err("Name cannot contain null bytes.".to_string());
    }
    if trimmed.starts_with('/') || trimmed.starts_with('\\') {
        return Err("Path must be relative.".to_string());
    }
    if !allow_trailing_sep && (trimmed.ends_with('/') || trimmed.ends_with('\\')) {
        return Err("File name cannot end with a path separator.".to_string());
    }
    if trimmed.split(['/', '\\']).any(|segment| segment == "..") {
        return Err("Path cannot contain '..'.".to_string());
    }

    let path = Path::new(trimmed);
    if path.is_absolute() {
        return Err("Path must be relative.".to_string());
    }

    let mut clean = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            Component::ParentDir => return Err("Path cannot contain '..'.".to_string()),
            Component::RootDir | Component::Prefix(_) => {
                return Err("Path must be relative.".to_string());
            }
        }
    }

    if clean.as_os_str().is_empty() {
        return Err("Name cannot be '.'.".to_string());
    }
    Ok(clean)
}

fn is_same_entry(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (fs::symlink_metadata(a), fs::symlink_metadata(b)) {
            (Ok(ma), Ok(mb)) => ma.dev() == mb.dev() && ma.ino() == mb.ino(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (a, b);
        true
    }
}

fn to_crlf(content: &str) -> String {
    let mut out = String::with_capacity(content.len());
    let mut prev_cr = false;
    for ch in content.chars() {
        if ch == '\n' && !prev_cr {
            out.push('\r');
        }
        out.push(ch);
        prev_cr = ch == '\r';
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(label: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let name = format!("ide-rust-fs-test-{label}-{}-{nanos}-{id}", std::process::id());
            let path = std::env::temp_dir().join(name);
            fs::create_dir_all(&path).expect("create temp test dir");
            let canonical = fs::canonicalize(&path).unwrap_or(path);
            Self { path: canonical }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn sorting_dirs_before_files_case_insensitive() {
        let tmp = TempDir::new("sort");
        fs::write(tmp.path().join("zebra.rs"), "").unwrap();
        fs::write(tmp.path().join("Beta.rs"), "").unwrap();
        fs::write(tmp.path().join("alpha.rs"), "").unwrap();
        fs::create_dir(tmp.path().join("src")).unwrap();
        fs::create_dir(tmp.path().join("Docs")).unwrap();
        fs::create_dir(tmp.path().join("assets")).unwrap();

        let mut tree = FileTree::default();
        tree.open_folder(tmp.path().to_path_buf()).unwrap();

        let entries: Vec<(&str, bool)> = tree
            .nodes
            .iter()
            .map(|n| (n.name.as_str(), n.is_dir))
            .collect();
        assert_eq!(
            entries,
            vec![
                ("assets", true),
                ("Docs", true),
                ("src", true),
                ("alpha.rs", false),
                ("Beta.rs", false),
                ("zebra.rs", false),
            ]
        );
    }

    #[test]
    fn hidden_and_default_ignored_dirs_filtering() {
        let tmp = TempDir::new("hidden");
        fs::write(tmp.path().join(".env"), "").unwrap();
        fs::write(tmp.path().join("main.rs"), "").unwrap();
        for dir in DEFAULT_IGNORED_DIRS {
            fs::create_dir(tmp.path().join(dir)).unwrap();
        }
        fs::create_dir(tmp.path().join("src")).unwrap();

        let mut tree = FileTree::default();
        tree.open_folder(tmp.path().to_path_buf()).unwrap();
        let names: Vec<&str> = tree.nodes.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, vec!["src", "main.rs"]);

        tree.show_hidden = true;
        tree.refresh().unwrap();
        let names_with_hidden: Vec<&str> = tree.nodes.iter().map(|n| n.name.as_str()).collect();
        assert!(names_with_hidden.contains(&".env"));
        assert!(names_with_hidden.contains(&".git"));
        assert!(names_with_hidden.contains(&"target"));
        assert!(names_with_hidden.contains(&"node_modules"));
        assert!(names_with_hidden.contains(&"src"));
        assert!(names_with_hidden.contains(&"main.rs"));
    }

    #[test]
    fn open_folder_validates_and_resets_state() {
        let tmp = TempDir::new("open");
        let file = tmp.path().join("file.txt");
        fs::write(&file, "hi").unwrap();
        let dir_a = tmp.path().join("a");
        let dir_b = tmp.path().join("b");
        fs::create_dir(&dir_a).unwrap();
        fs::create_dir(&dir_b).unwrap();

        let mut tree = FileTree::default();
        assert!(tree.open_folder(tmp.path().join("missing")).is_err());
        assert!(tree.open_folder(file).is_err());

        tree.open_folder(dir_a.clone()).unwrap();
        tree.expanded.insert(dir_a.join("sub"));
        tree.selected = Some(dir_a.join("x.rs"));
        tree.filter = "foo".to_string();

        tree.open_folder(dir_b.clone()).unwrap();
        assert_eq!(tree.root.as_deref(), Some(dir_b.as_path()));
        assert!(tree.expanded.is_empty());
        assert!(tree.selected.is_none());
        assert!(tree.filter.is_empty());
    }

    #[test]
    fn refresh_preserves_expanded_and_prunes_missing() {
        let tmp = TempDir::new("refresh");
        let mut tree = FileTree::default();
        assert!(tree.refresh().is_ok());

        let keep_dir = tmp.path().join("keep");
        let gone_dir = tmp.path().join("gone");
        let gone_file = tmp.path().join("old.rs");
        fs::create_dir(&keep_dir).unwrap();
        fs::create_dir(&gone_dir).unwrap();
        fs::write(&gone_file, "").unwrap();

        tree.open_folder(tmp.path().to_path_buf()).unwrap();
        tree.expanded.insert(keep_dir.clone());
        tree.expanded.insert(gone_dir.clone());
        tree.selected = Some(gone_file.clone());

        fs::remove_dir(&gone_dir).unwrap();
        fs::remove_file(&gone_file).unwrap();
        tree.refresh().unwrap();

        assert!(tree.expanded.contains(&keep_dir));
        assert!(!tree.expanded.contains(&gone_dir));
        assert!(tree.selected.is_none());

        let keep_file = keep_dir.join("mod.rs");
        fs::write(&keep_file, "").unwrap();
        tree.selected = Some(keep_file.clone());
        tree.refresh().unwrap();
        assert_eq!(tree.selected.as_deref(), Some(keep_file.as_path()));
    }

    #[test]
    fn root_name_and_toggle_dir() {
        let tmp = TempDir::new("root-toggle");
        let mut tree = FileTree::default();
        assert_eq!(tree.root_name(), None);

        tree.open_folder(tmp.path().to_path_buf()).unwrap();
        let expected_name = tmp
            .path()
            .file_name()
            .map(|n| n.to_string_lossy().into_owned());
        assert_eq!(tree.root_name(), expected_name);

        let sub = tmp.path().join("sub");
        tree.toggle_dir(&sub);
        assert!(tree.expanded.contains(&sub));
        tree.toggle_dir(&sub);
        assert!(!tree.expanded.contains(&sub));
    }

    #[test]
    fn node_matches_filter_checks_self_and_descendants() {
        let tree_node = FileNode {
            name: "src".to_string(),
            path: PathBuf::from("/proj/src"),
            is_dir: true,
            children: vec![FileNode {
                name: "nested".to_string(),
                path: PathBuf::from("/proj/src/nested"),
                is_dir: true,
                children: vec![FileNode {
                    name: "EditorView.rs".to_string(),
                    path: PathBuf::from("/proj/src/nested/EditorView.rs"),
                    is_dir: false,
                    children: Vec::new(),
                }],
            }],
        };

        assert!(FileTree::node_matches_filter(&tree_node, ""));
        assert!(FileTree::node_matches_filter(&tree_node, "src"));
        assert!(FileTree::node_matches_filter(&tree_node, "editorview"));
        assert!(FileTree::node_matches_filter(&tree_node, "nested"));
        assert!(!FileTree::node_matches_filter(&tree_node, "missing"));
    }

    #[test]
    fn expand_ancestors_adds_dirs_below_root() {
        let tmp = TempDir::new("ancestors");
        let mut tree = FileTree::default();
        tree.open_folder(tmp.path().to_path_buf()).unwrap();

        let a = tmp.path().join("a");
        let b = a.join("b");
        let file = b.join("main.rs");
        tree.expand_ancestors(&file);

        assert!(tree.expanded.contains(&a));
        assert!(tree.expanded.contains(&b));
        assert!(!tree.expanded.contains(tmp.path()));

        let outside = Path::new("/nonexistent/other/file.rs");
        tree.expand_ancestors(outside);
        assert_eq!(tree.expanded.len(), 2);
    }

    #[test]
    fn target_dir_for_creation_selection_cases() {
        let tmp = TempDir::new("target-dir");
        let sub = tmp.path().join("sub");
        let file = sub.join("lib.rs");
        fs::create_dir(&sub).unwrap();
        fs::write(&file, "").unwrap();

        let mut tree = FileTree::default();
        assert_eq!(tree.target_dir_for_creation(), None);

        tree.open_folder(tmp.path().to_path_buf()).unwrap();
        assert_eq!(tree.target_dir_for_creation().as_deref(), Some(tmp.path()));

        tree.selected = Some(sub.clone());
        assert_eq!(tree.target_dir_for_creation().as_deref(), Some(sub.as_path()));

        tree.selected = Some(file);
        assert_eq!(tree.target_dir_for_creation().as_deref(), Some(sub.as_path()));

        tree.selected = Some(tmp.path().join("deleted.rs"));
        assert_eq!(tree.target_dir_for_creation().as_deref(), Some(tmp.path()));
    }

    #[test]
    fn relative_display_inside_and_outside_root() {
        let tmp = TempDir::new("rel-display");
        let mut tree = FileTree::default();
        tree.open_folder(tmp.path().to_path_buf()).unwrap();

        assert_eq!(tree.relative_display(tmp.path()), ".");
        assert_eq!(
            tree.relative_display(&tmp.path().join("src").join("main.rs")),
            "src/main.rs"
        );
        let outside = PathBuf::from("/outside/path/file.rs");
        assert_eq!(tree.relative_display(&outside), outside.display().to_string());
    }

    #[test]
    fn create_file_and_dir_nested() {
        let tmp = TempDir::new("create");
        let file = create_file(tmp.path(), "a/b/c.rs").unwrap();
        assert!(file.is_file());
        assert_eq!(fs::read_to_string(&file).unwrap(), "");

        let dir = create_dir(tmp.path(), "x/y/z").unwrap();
        assert!(dir.is_dir());
    }

    #[test]
    fn create_rejects_invalid_and_duplicate_paths() {
        let tmp = TempDir::new("create-invalid");
        create_file(tmp.path(), "exists.rs").unwrap();
        create_dir(tmp.path(), "exists_dir").unwrap();

        for bad in [
            "",
            "   ",
            "/abs.rs",
            "\\abs.rs",
            "../escape.rs",
            "a/../b.rs",
            "a\\..\\b.rs",
            ".",
            "./.",
            "dir/",
            "exists.rs",
        ] {
            assert!(create_file(tmp.path(), bad).is_err(), "expected err for {bad:?}");
        }

        for bad in ["", "   ", "/abs", "../escape", "a/../b", ".", "exists_dir", "exists.rs"] {
            assert!(create_dir(tmp.path(), bad).is_err(), "expected err for {bad:?}");
        }
    }

    #[test]
    fn rename_entry_valid_and_invalid() {
        let tmp = TempDir::new("rename");
        let file = create_file(tmp.path(), "foo.rs").unwrap();
        let other = create_file(tmp.path(), "bar.rs").unwrap();
        assert!(other.is_file());

        for bad in ["", "   ", "a/b.rs", "a\\b.rs", "..", ".", "bar.rs"] {
            assert!(rename_entry(&file, bad).is_err(), "expected err for {bad:?}");
        }

        let same = rename_entry(&file, "foo.rs").unwrap();
        assert_eq!(same, file);

        let renamed = rename_entry(&file, "Foo.rs").unwrap();
        assert_eq!(renamed, tmp.path().join("Foo.rs"));
        assert!(renamed.is_file());
        assert!(!file.exists() || is_same_entry(&file, &renamed));

        let dir = create_dir(tmp.path(), "old_dir").unwrap();
        let renamed_dir = rename_entry(&dir, "new_dir").unwrap();
        assert!(renamed_dir.is_dir());
        assert!(!dir.exists());
    }

    #[test]
    fn delete_entry_file_dir_guards_and_symlink() {
        let tmp = TempDir::new("delete");
        assert!(delete_entry(Path::new("")).is_err());
        assert!(delete_entry(Path::new("/")).is_err());
        assert!(delete_entry(Path::new(".")).is_err());
        assert!(delete_entry(Path::new("..")).is_err());

        let file = create_file(tmp.path(), "a.txt").unwrap();
        delete_entry(&file).unwrap();
        assert!(!file.exists());

        let dir = create_dir(tmp.path(), "folder/sub").unwrap();
        create_file(&dir, "inner.txt").unwrap();
        let folder = tmp.path().join("folder");
        delete_entry(&folder).unwrap();
        assert!(!folder.exists());

        #[cfg(unix)]
        {
            let target_dir = create_dir(tmp.path(), "target_dir").unwrap();
            let sentinel = create_file(&target_dir, "keep.txt").unwrap();
            let link_path = tmp.path().join("dir_link");
            std::os::unix::fs::symlink(&target_dir, &link_path).unwrap();

            delete_entry(&link_path).unwrap();
            assert!(link_path.symlink_metadata().is_err());
            assert!(target_dir.is_dir());
            assert!(sentinel.is_file());
        }
    }

    #[test]
    fn read_text_file_binary_utf8_and_size_limit() {
        let tmp = TempDir::new("read-errors");

        let bin = tmp.path().join("bin.dat");
        fs::write(&bin, b"abc\0def").unwrap();
        assert!(read_text_file(&bin).is_err());

        let bad_utf8 = tmp.path().join("invalid.txt");
        fs::write(&bad_utf8, [0xff, 0xfe, 0xfd]).unwrap();
        let utf8_err = read_text_file(&bad_utf8).unwrap_err();
        assert!(utf8_err.contains("UTF-8"), "unexpected error: {utf8_err}");

        let large = tmp.path().join("large.txt");
        let file = fs::File::create(&large).unwrap();
        file.set_len(MAX_TEXT_FILE_BYTES + 1).unwrap();
        drop(file);
        let size_err = read_text_file(&large).unwrap_err();
        assert!(size_err.contains("10 MB"), "unexpected error: {size_err}");
    }

    #[test]
    fn crlf_read_write_roundtrip() {
        let tmp = TempDir::new("crlf");
        let crlf_file = tmp.path().join("win.txt");
        fs::write(&crlf_file, "one\r\ntwo\r\nthree").unwrap();

        let (text, was_crlf) = read_text_file(&crlf_file).unwrap();
        assert!(was_crlf);
        assert_eq!(text, "one\ntwo\nthree");

        let lf_file = tmp.path().join("unix.txt");
        write_text_file(&lf_file, &text, false).unwrap();
        let (lf_text, lf_flag) = read_text_file(&lf_file).unwrap();
        assert!(!lf_flag);
        assert_eq!(lf_text, "one\ntwo\nthree");

        let mixed_out = tmp.path().join("nested").join("mixed.txt");
        write_text_file(&mixed_out, "a\r\nb\nc\r\n", true).unwrap();
        let raw = fs::read_to_string(&mixed_out).unwrap();
        assert_eq!(raw, "a\r\nb\r\nc\r\n");
        assert!(!raw.contains("\r\r\n"));
    }
}
