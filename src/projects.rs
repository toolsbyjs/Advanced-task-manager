//! Project cleaner (in the spirit of `kondo`): finds software projects under a folder by their
//! marker files, measures the build output and dependency folders they can regenerate
//! (`target`, `node_modules`, `bin`/`obj`, `__pycache__`, …) and removes the ones the person
//! picks. Only folders listed for a detected project type are ever touched, each is checked
//! again right before removal, and links/junctions are never followed.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// How a project type is recognised.
#[derive(Clone, Copy, Debug)]
pub enum Marker {
    /// A file with exactly this name (any case).
    File(&'static str),
    /// Any file with this extension (without the dot, any case).
    Ext(&'static str),
    /// A file at this path relative to the folder.
    Rel(&'static str),
}

pub struct Kind {
    pub name: &'static str,
    pub markers: &'static [Marker],
    /// Folders (directly inside the project) that the tool chain recreates.
    pub artifacts: &'static [&'static str],
    /// Recognising this kind hides these more generic kinds for the same folder.
    pub hides: &'static [&'static str],
}

use Marker::*;

/// The project types, most specific first.
pub const KINDS: &[Kind] = &[
    Kind { name: "Unity", markers: &[File("Assembly-CSharp.csproj"), Rel("ProjectSettings/ProjectVersion.txt")], artifacts: &["Library", "Temp", "Obj", "Logs", "MemoryCaptures", "Build", "Builds"], hides: &[".NET"] },
    Kind { name: "Unreal Engine", markers: &[Ext("uproject")], artifacts: &["Binaries", "Intermediate", "DerivedDataCache"], hides: &[".NET"] },
    Kind { name: "Godot", markers: &[File("project.godot")], artifacts: &[".godot", ".import"], hides: &[".NET"] },
    Kind { name: "Rust", markers: &[File("Cargo.toml")], artifacts: &["target", ".xwin-cache"], hides: &[] },
    Kind { name: "Node.js", markers: &[File("package.json")], artifacts: &["node_modules", ".angular", ".next", ".nuxt", ".svelte-kit", ".parcel-cache", ".turbo"], hides: &[] },
    Kind { name: "Python", markers: &[Ext("py"), File("pyproject.toml"), File("setup.py"), File("requirements.txt")], artifacts: &["__pycache__", "__pypackages__", ".pytest_cache", ".mypy_cache", ".ruff_cache", ".tox", ".nox", ".hypothesis"], hides: &[] },
    Kind { name: ".NET", markers: &[Ext("csproj"), Ext("fsproj"), Ext("vbproj")], artifacts: &["bin", "obj"], hides: &[] },
    Kind { name: "Maven", markers: &[File("pom.xml")], artifacts: &["target"], hides: &[] },
    Kind { name: "Gradle", markers: &[File("build.gradle"), File("build.gradle.kts")], artifacts: &["build", ".gradle"], hides: &[] },
    Kind { name: "SBT", markers: &[File("build.sbt")], artifacts: &["target", "project/target"], hides: &[] },
    Kind { name: "CMake", markers: &[File("CMakeLists.txt")], artifacts: &["build", "cmake-build-debug", "cmake-build-release", "cmake-build-relwithdebinfo", "cmake-build-minsizerel"], hides: &[] },
    Kind { name: "Haskell Stack", markers: &[File("stack.yaml")], artifacts: &[".stack-work"], hides: &[] },
    Kind { name: "Haskell Cabal", markers: &[Ext("cabal")], artifacts: &["dist-newstyle"], hides: &[] },
    Kind { name: "PHP Composer", markers: &[File("composer.json")], artifacts: &["vendor"], hides: &[] },
    Kind { name: "Dart / Flutter", markers: &[File("pubspec.yaml")], artifacts: &[".dart_tool", "build"], hides: &[] },
    Kind { name: "Elixir", markers: &[File("mix.exs")], artifacts: &["_build", "deps", ".elixir_ls", ".lexical"], hides: &[] },
    Kind { name: "Swift", markers: &[File("Package.swift")], artifacts: &[".build", ".swiftpm"], hides: &[] },
    Kind { name: "Zig", markers: &[File("build.zig")], artifacts: &["zig-cache", ".zig-cache", "zig-out"], hides: &[] },
    Kind { name: "Terraform", markers: &[Ext("tf")], artifacts: &[".terraform"], hides: &[] },
    Kind { name: "Jupyter", markers: &[Ext("ipynb")], artifacts: &[".ipynb_checkpoints"], hides: &[] },
];

/// Folders never walked into.
const SKIP: &[&str] = &[".git", ".hg", ".svn", "$recycle.bin", "system volume information", "windows", "program files", "program files (x86)", "programdata", "appdata"];

#[derive(Clone, Debug)]
pub struct Artifact {
    /// Path relative to the project, e.g. `target` or `project/target`.
    pub name: String,
    pub path: PathBuf,
    pub bytes: u64,
    pub files: u64,
}

#[derive(Clone, Debug)]
pub struct Project {
    pub path: PathBuf,
    pub name: String,
    pub kinds: Vec<&'static str>,
    pub artifacts: Vec<Artifact>,
    pub bytes: u64,
    /// Newest change to the project's own files and folders (artifacts left out), Unix seconds.
    pub modified: i64,
}

/// A scan running in the background, with live progress.
#[derive(Default)]
pub struct Scan {
    pub dirs: AtomicU64,
    pub found: AtomicU64,
    pub bytes: AtomicU64,
    pub cancel: AtomicBool,
    pub done: AtomicBool,
    pub current: Mutex<String>,
    pub result: Mutex<Option<Result<Vec<Project>, String>>>,
}

fn unix(t: std::io::Result<SystemTime>) -> i64 {
    t.ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0)
}

#[cfg(windows)]
fn is_link(md: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    md.file_attributes() & 0x400 != 0 // FILE_ATTRIBUTE_REPARSE_POINT
}
#[cfg(not(windows))]
fn is_link(md: &std::fs::Metadata) -> bool {
    md.file_type().is_symlink()
}

/// Which kinds the entries of a folder show (names already lower-cased).
fn kinds_for(dir: &Path, files: &[String]) -> Vec<&'static Kind> {
    let mut out: Vec<&'static Kind> = KINDS
        .iter()
        .filter(|k| {
            k.markers.iter().any(|m| match m {
                File(n) => files.iter().any(|f| f == &n.to_lowercase()),
                Ext(e) => {
                    let suffix = format!(".{}", e.to_lowercase());
                    files.iter().any(|f| f.ends_with(&suffix))
                }
                Rel(r) => dir.join(r.replace('/', "\\")).is_file(),
            })
        })
        .collect();
    let hidden: Vec<&str> = out.iter().flat_map(|k| k.hides.iter().copied()).collect();
    out.retain(|k| !hidden.contains(&k.name));
    out
}

/// Size and file count of a folder tree (links are not followed).
fn tree_size(p: &Path, cancel: &AtomicBool) -> (u64, u64) {
    let mut bytes = 0;
    let mut files = 0;
    let mut stack = vec![p.to_path_buf()];
    while let Some(d) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let Ok(md) = std::fs::symlink_metadata(e.path()) else { continue };
            if is_link(&md) {
                continue;
            }
            if md.is_dir() {
                stack.push(e.path());
            } else {
                bytes += md.len();
                files += 1;
            }
        }
    }
    (bytes, files)
}

/// Walk `roots`, find projects and measure their artifact folders.
pub fn scan(roots: &[PathBuf], st: &Scan) -> Result<Vec<Project>, String> {
    let mut projects: Vec<Project> = vec![];
    // drop folders that sit inside another chosen folder, so nothing is found twice
    let norm = |p: &Path| {
        let s = p.to_string_lossy().to_lowercase().replace('/', "\\");
        if s.ends_with('\\') { s } else { format!("{s}\\") }
    };
    let existing: Vec<PathBuf> = roots.iter().filter(|r| r.is_dir()).cloned().collect();
    let mut stack: Vec<PathBuf> = vec![];
    for (i, r) in existing.iter().enumerate() {
        let nr = norm(r);
        let inside_other = existing.iter().enumerate().any(|(j, o)| {
            let no = norm(o);
            j != i && nr.starts_with(&no) && (nr != no || j < i)
        });
        if !inside_other {
            stack.push(r.clone());
        }
    }
    if stack.is_empty() {
        return Err("None of the chosen folders exists.".into());
    }
    while let Some(dir) = stack.pop() {
        if st.cancel.load(Ordering::Relaxed) {
            break;
        }
        st.dirs.fetch_add(1, Ordering::Relaxed);
        if st.dirs.load(Ordering::Relaxed) % 64 == 0 {
            *st.current.lock().unwrap() = dir.to_string_lossy().to_string();
        }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        let mut files: Vec<String> = vec![];
        let mut subdirs: Vec<(String, PathBuf)> = vec![];
        let mut newest = 0i64;
        for e in rd.flatten() {
            let Ok(md) = std::fs::symlink_metadata(e.path()) else { continue };
            let name = e.file_name().to_string_lossy().to_string();
            if is_link(&md) {
                continue;
            }
            if md.is_dir() {
                subdirs.push((name, e.path()));
            } else {
                newest = newest.max(unix(md.modified()));
                files.push(name.to_lowercase());
            }
        }
        let kinds = kinds_for(&dir, &files);
        let mut artifact_names: Vec<String> = vec![];
        if !kinds.is_empty() {
            let mut arts: Vec<Artifact> = vec![];
            for k in &kinds {
                for a in k.artifacts {
                    if artifact_names.iter().any(|x| x.eq_ignore_ascii_case(a)) {
                        continue;
                    }
                    let p = dir.join(a.replace('/', "\\"));
                    let Ok(md) = std::fs::symlink_metadata(&p) else { continue };
                    if !md.is_dir() || is_link(&md) {
                        continue;
                    }
                    let (bytes, nfiles) = tree_size(&p, &st.cancel);
                    st.bytes.fetch_add(bytes, Ordering::Relaxed);
                    artifact_names.push(a.to_string());
                    arts.push(Artifact { name: a.to_string(), path: p, bytes, files: nfiles });
                }
            }
            if !arts.is_empty() {
                // project age: newest of its own files and non-artifact folders
                for (n, p) in &subdirs {
                    if artifact_names.iter().any(|a| a.eq_ignore_ascii_case(n)) {
                        continue;
                    }
                    if n.eq_ignore_ascii_case(".git") {
                        continue;
                    }
                    if let Ok(md) = std::fs::metadata(p) {
                        newest = newest.max(unix(md.modified()));
                    }
                }
                let bytes = arts.iter().map(|a| a.bytes).sum();
                st.found.fetch_add(1, Ordering::Relaxed);
                projects.push(Project {
                    name: dir.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| dir.to_string_lossy().to_string()),
                    path: dir.clone(),
                    kinds: kinds.iter().map(|k| k.name).collect(),
                    artifacts: arts,
                    bytes,
                    modified: newest,
                });
            }
        }
        for (n, p) in subdirs {
            let low = n.to_lowercase();
            if SKIP.contains(&low.as_str()) || low == "site-packages" {
                continue;
            }
            // Python virtual environments hold installed packages, not projects
            if p.join("pyvenv.cfg").is_file() {
                continue;
            }
            // never walk into a project's own artifact folders
            if artifact_names.iter().any(|a| a.eq_ignore_ascii_case(&n)) || low == "node_modules" {
                continue;
            }
            stack.push(p);
        }
    }
    projects.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    Ok(projects)
}

/// Start a scan on a background thread; poll the returned state.
pub fn start_scan(roots: Vec<PathBuf>, ctx: egui::Context) -> Arc<Scan> {
    let st = Arc::new(Scan::default());
    let s2 = st.clone();
    std::thread::spawn(move || {
        let r = scan(&roots, &s2);
        *s2.result.lock().unwrap() = Some(r);
        s2.done.store(true, Ordering::SeqCst);
        ctx.request_repaint();
    });
    st
}

/// Re-check right before removal that `a` is still an artifact folder of a project of one of `kinds`.
fn still_artifact(project: &Path, a: &Artifact) -> Result<(), String> {
    let md = std::fs::symlink_metadata(&a.path).map_err(|_| format!("{} is gone already", a.path.display()))?;
    if !md.is_dir() || is_link(&md) {
        return Err(format!("{} is not a plain folder any more; skipped", a.path.display()));
    }
    if a.path.parent().map(|p| p != project).unwrap_or(true) && !a.name.contains('/') {
        return Err(format!("{} is not inside its project; skipped", a.path.display()));
    }
    let files: Vec<String> = std::fs::read_dir(project)
        .map_err(|e| e.to_string())?
        .flatten()
        .filter(|e| e.path().is_file())
        .map(|e| e.file_name().to_string_lossy().to_lowercase())
        .collect();
    let ok = kinds_for(project, &files).iter().any(|k| k.artifacts.iter().any(|n| n.eq_ignore_ascii_case(&a.name)));
    if ok {
        Ok(())
    } else {
        Err(format!("{} no longer looks like a project; skipped", project.display()))
    }
}

/// Progress of a clean-up.
#[derive(Default)]
pub struct Clean {
    pub total: AtomicU64,
    pub done_items: AtomicU64,
    pub freed: AtomicU64,
    pub finished: AtomicBool,
    pub errors: Mutex<Vec<String>>,
    pub current: Mutex<String>,
}

/// Remove artifact folders: to the Recycle Bin, or permanently when `permanent`.
pub fn start_clean(items: Vec<(PathBuf, Artifact)>, permanent: bool, ctx: egui::Context) -> Arc<Clean> {
    let st = Arc::new(Clean::default());
    st.total.store(items.len() as u64, Ordering::SeqCst);
    let s2 = st.clone();
    std::thread::spawn(move || {
        for (project, a) in items {
            *s2.current.lock().unwrap() = a.path.to_string_lossy().to_string();
            ctx.request_repaint();
            let r = still_artifact(&project, &a).and_then(|_| {
                if permanent {
                    std::fs::remove_dir_all(&a.path).map_err(|e| format!("{}: {e}", a.path.display()))
                } else {
                    crate::disk::recycle(&a.path.to_string_lossy()).map_err(|e| format!("{}: {e}", a.path.display()))
                }
            });
            match r {
                Ok(()) => {
                    s2.freed.fetch_add(a.bytes, Ordering::SeqCst);
                }
                Err(e) => s2.errors.lock().unwrap().push(e),
            }
            s2.done_items.fetch_add(1, Ordering::SeqCst);
        }
        s2.finished.store(true, Ordering::SeqCst);
        ctx.request_repaint();
    });
    st
}

/// Folders worth offering as starting points (only those that exist).
pub fn suggested_roots() -> Vec<PathBuf> {
    let mut v = vec![];
    if let Ok(h) = std::env::var("USERPROFILE") {
        let h = PathBuf::from(h);
        for sub in ["source\\repos", "source", "Projects", "projects", "dev", "Dev", "code", "Code", "repos", "git", "GitHub", "Documents", "Desktop"] {
            let p = h.join(sub);
            if p.is_dir() && !v.iter().any(|x: &PathBuf| x.to_string_lossy().eq_ignore_ascii_case(&p.to_string_lossy())) {
                v.push(p);
            }
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(p: &Path, text: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    #[test]
    fn finds_and_cleans_only_artifacts() {
        let root = std::env::temp_dir().join(format!("atm_projects_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        // a Rust project with build output, a Node project with dependencies,
        // and a plain folder that merely has a "target" folder
        write(&root.join("rusty/Cargo.toml"), "[package]");
        write(&root.join("rusty/src/main.rs"), "fn main() {}");
        write(&root.join("rusty/target/debug/app.exe"), &"x".repeat(5000));
        write(&root.join("web/package.json"), "{}");
        write(&root.join("web/index.js"), "1");
        write(&root.join("web/node_modules/lib/a.js"), &"y".repeat(3000));
        write(&root.join("notes/target/keep.txt"), "mine");
        let st = Scan::default();
        let found = scan(&[root.clone()], &st).unwrap();
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found.iter().all(|p| !p.path.ends_with("notes")));
        let rust = found.iter().find(|p| p.kinds.contains(&"Rust")).unwrap();
        assert_eq!(rust.bytes, 5000);
        let items: Vec<(PathBuf, Artifact)> = found.iter().flat_map(|p| p.artifacts.iter().map(|a| (p.path.clone(), a.clone())).collect::<Vec<_>>()).collect();
        let c = start_clean(items, true, egui::Context::default());
        for _ in 0..200 {
            if c.finished.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(c.errors.lock().unwrap().is_empty(), "{:?}", c.errors.lock().unwrap());
        assert_eq!(c.freed.load(Ordering::SeqCst), 8000);
        assert!(!root.join("rusty/target").exists());
        assert!(!root.join("web/node_modules").exists());
        assert!(root.join("rusty/src/main.rs").exists());
        assert!(root.join("web/index.js").exists());
        assert!(root.join("notes/target/keep.txt").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
