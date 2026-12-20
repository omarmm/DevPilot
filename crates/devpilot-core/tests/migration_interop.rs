//! The bundle format must stay readable by the classic app, and the reverse.
//! Skipped when python3 is not installed.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use devpilot_core::paths::AppPaths;
use devpilot_core::process::FakeRunner;
use devpilot_core::tasks::{NullSink, TaskManager};
use devpilot_core::usecases::{Ctx, migration};

const SCRIPT: &str = r#"
import importlib.util, sys, types
for name in ("tkinter", "tkinter.ttk", "tkinter.messagebox", "tkinter.filedialog", "tkinter.simpledialog"):
    sys.modules[name] = types.ModuleType(name)
tk = sys.modules["tkinter"]
tk.Tk = tk.Toplevel = tk.Frame = object
for part in ("ttk", "messagebox", "filedialog", "simpledialog"):
    setattr(tk, part, sys.modules["tkinter." + part])
spec = importlib.util.spec_from_file_location("legacy", sys.argv[1])
legacy = importlib.util.module_from_spec(spec)
spec.loader.exec_module(legacy)

class Backup:
    def create(self, extra_files=()):
        from pathlib import Path
        dest = Path(sys.argv[4]) / "legacy-safety"
        dest.mkdir(parents=True, exist_ok=True)
        return dest

if sys.argv[2] == "export":
    legacy.create_workstation_bundle(sys.argv[3], sys.argv[4], include_workspaces=True)
else:
    legacy.restore_workstation_bundle(sys.argv[3], sys.argv[4], Backup())
"#;

fn legacy(args: &[&Path]) -> bool {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../linux_work_setup.py");
    let output = Command::new("python3")
        .args(["-I", "-c", SCRIPT])
        .arg(source)
        .args(args)
        .output();
    match output {
        Ok(output) => {
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            true
        }
        Err(_) => false,
    }
}

fn write(home: &Path, relative: &str, text: &str) {
    let path = home.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn seed(home: &Path) {
    write(
        home,
        ".claude/settings.json",
        r#"{"apiKey":"secret","mode":"a"}"#,
    );
    write(home, "Projects/app/README.md", "hello\n");
}

fn check(home: &Path) {
    assert_eq!(
        fs::read_to_string(home.join("Projects/app/README.md")).unwrap(),
        "hello\n"
    );
    let settings = fs::read_to_string(home.join(".claude/settings.json")).unwrap();
    assert!(
        settings.contains("mode") && !settings.contains("secret"),
        "{settings}"
    );
}

fn ctx(home: &Path) -> Ctx {
    Ctx {
        runner: Arc::new(FakeRunner::new()),
        paths: AppPaths::new(home),
        tasks: TaskManager::new(Arc::new(NullSink)),
    }
}

#[test]
fn classic_bundle_restores_here() {
    let dir = tempfile::tempdir().unwrap();
    let (source, target) = (dir.path().join("a"), dir.path().join("b"));
    fs::create_dir_all(&target).unwrap();
    seed(&source);
    let bundle = dir.path().join("classic.zip");
    if !legacy(&[Path::new("export"), &source, &bundle]) {
        return;
    }
    migration::restore_bundle(&ctx(&target), &bundle, &mut |_| Ok(())).unwrap();
    check(&target);
}

#[test]
fn our_bundle_restores_in_the_classic_app() {
    let dir = tempfile::tempdir().unwrap();
    let (source, target) = (dir.path().join("a"), dir.path().join("b"));
    fs::create_dir_all(&target).unwrap();
    seed(&source);
    let bundle = dir.path().join("ours.zip");
    migration::export_bundle(&AppPaths::new(&source), &bundle, true, &mut |_| Ok(())).unwrap();
    if legacy(&[Path::new("import"), &bundle, &target]) {
        check(&target);
    }
}
