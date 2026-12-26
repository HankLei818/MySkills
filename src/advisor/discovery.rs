//! Find known installed CLIs without starting a shell or reading agent credentials.
use crate::store::{Store, meta, write_meta};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::{
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Codex,
    FreeHand,
    Pi,
}

const ORDER: [Kind; 3] = [Kind::Codex, Kind::FreeHand, Kind::Pi];
const PREFERENCE: &str = "advisor-cli-v1";
const FREEHAND_QUICK: &str = "advisor-freehand-quick";

pub fn quick_mode(db: &Store) -> Result<bool> {
    Ok(meta(&db.db()?, FREEHAND_QUICK, Value::Bool(false))? == true)
}
pub fn set_quick_mode(db: &Store, enabled: bool) -> Result<()> {
    write_meta(&db.db()?, FREEHAND_QUICK, &Value::Bool(enabled))
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::FreeHand => "FreeHand",
            Self::Pi => "Pi",
        }
    }
    fn binary(self) -> String {
        format!(
            "{}{}",
            self.name().to_ascii_lowercase(),
            env::consts::EXE_SUFFIX
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Agent {
    pub kind: Kind,
    pub path: PathBuf,
}

// Never persist a command or executable path from a workspace.
pub fn preference(db: &Store) -> Result<Option<Kind>> {
    let value = meta(&db.db()?, PREFERENCE, Value::Null)?;
    Ok(ORDER.into_iter().find(|kind| value == kind.name()))
}

pub fn remember(db: &Store, kind: Kind) -> Result<()> {
    write_meta(&db.db()?, PREFERENCE, &json!(kind.name()))
}

fn allowed(path: &Path, home: &Path, cwd: &Path, executable: bool) -> bool {
    if !path.is_absolute() {
        return false;
    }
    let Ok(target) = path.canonicalize() else {
        return false;
    };
    let directory = if executable {
        target.parent().unwrap_or(&target)
    } else {
        &target
    };
    // A local checkout must not be able to shadow a CLI through PATH or a
    // symlink. Finder/launchd can also have / or the home directory as cwd.
    if directory == cwd || (!home.starts_with(cwd) && directory.starts_with(cwd)) {
        return false;
    }
    let Ok(info) = target.metadata() else {
        return false;
    };
    if (executable && !info.is_file()) || (!executable && !info.is_dir()) {
        return false;
    }
    #[cfg(unix)]
    {
        use std::{os::unix::fs::MetadataExt, sync::LazyLock};
        static USER: LazyLock<Option<u32>> =
            LazyLock::new(|| Some(env::home_dir()?.metadata().ok()?.uid()));
        if (info.uid() != 0 && Some(info.uid()) != *USER)
            || info.mode() & 0o002 != 0
            || (executable && info.mode() & 0o111 == 0)
        {
            return false;
        }
    }
    #[cfg(windows)]
    if executable
        && !target
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    {
        return false;
    }
    true
}

fn directories(home: &Path, cwd: &Path) -> Vec<PathBuf> {
    if !home.is_absolute() {
        return vec![];
    }
    let mut candidates = vec![
        home.join(".local/bin"),
        home.join(".cargo/bin"),
        home.join(".pi/agent/bin"),
    ];
    #[cfg(unix)]
    {
        for sub in [
            "miniconda3/bin",
            "anaconda3/bin",
            "miniforge3/bin",
            ".npm-global/bin",
            ".volta/bin",
            "bin",
        ] {
            candidates.push(home.join(sub));
        }
        candidates.extend(
            [
                "/opt/homebrew/bin",
                "/usr/local/bin",
                "/usr/bin",
                "/bin",
                "/snap/bin",
            ]
            .map(PathBuf::from),
        );
        // A GUI launched by Finder does not inherit the interactive nvm PATH.
        let mut versions = fs::read_dir(home.join(".nvm/versions/node"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name();
                let parts = name
                    .to_str()?
                    .strip_prefix('v')?
                    .split('.')
                    .map(str::parse::<u32>)
                    .collect::<Result<Vec<_>, _>>()
                    .ok()?;
                (parts.len() == 3).then(|| (parts, entry.path().join("bin")))
            })
            .collect::<Vec<_>>();
        versions.sort_unstable_by(|a, b| b.0.cmp(&a.0));
        candidates.extend(versions.into_iter().map(|(_, path)| path));
    }
    #[cfg(target_os = "macos")]
    for root in [PathBuf::from("/Applications"), home.join("Applications")] {
        for bundle in ["ChatGPT.app", "Codex.app"] {
            let resources = root.join(bundle).join("Contents/Resources");
            candidates.push(resources.join("codex-cli/CodexCLI.app/Contents/MacOS"));
            candidates.push(resources.join("codex-cli/bin"));
            candidates.push(resources);
        }
    }
    #[cfg(windows)]
    {
        for sub in [
            "miniconda3/Scripts",
            "anaconda3/Scripts",
            "scoop/shims",
            ".codex/bin",
            "AppData/Roaming/npm",
        ] {
            candidates.push(home.join(sub));
        }
        if let Some(local) = env::var_os("LOCALAPPDATA") {
            let local = PathBuf::from(local);
            for sub in [
                "Programs/Codex",
                "Programs/FreeHand",
                "Programs/Pi",
                "Microsoft/WinGet/Links",
                "miniconda3/Scripts",
            ] {
                candidates.push(local.join(sub));
            }
        }
    }
    if let Some(path) = env::var_os("PATH") {
        candidates.extend(env::split_paths(&path));
    }
    let mut dirs = Vec::new();
    for dir in candidates {
        if !dirs.contains(&dir) && allowed(&dir, home, cwd, false) {
            dirs.push(dir);
        }
    }
    dirs
}

fn find_in(dirs: &[PathBuf], home: &Path, cwd: &Path) -> Vec<Agent> {
    ORDER
        .into_iter()
        .filter_map(|kind| {
            let file = kind.binary();
            dirs.iter()
                .map(|dir| dir.join(&file))
                .find(|path| allowed(path, home, cwd, true))
                .map(|path| Agent { kind, path })
        })
        .collect()
}

pub fn discover(home: &Path) -> Vec<Agent> {
    let Ok(cwd) = env::current_dir().and_then(fs::canonicalize) else {
        return vec![];
    };
    find_in(&directories(home, &cwd), home, &cwd)
}

pub fn child_path(home: &Path) -> Result<OsString> {
    let cwd = env::current_dir()?.canonicalize()?;
    env::join_paths(directories(home, &cwd)).context("无法构造 Agent 运行路径")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stub(dir: &Path, kind: Kind) -> Result<PathBuf> {
        fs::create_dir_all(dir)?;
        let path = dir.join(kind.binary());
        fs::write(&path, b"never executed")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
        }
        Ok(path)
    }

    #[test]
    fn agents_are_unique_and_exclude_current_or_relative_directories() -> Result<()> {
        let root = tempfile::tempdir()?;
        let home = root.path().canonicalize()?;
        let cwd = home.join("checkout");
        let bin = home.join("bin");
        let other = home.join("other");
        stub(&cwd, Kind::Codex)?;
        let local = cwd.join("node_modules/.bin");
        stub(&local, Kind::FreeHand)?;
        stub(&other, Kind::Pi)?;
        stub(&other, Kind::Codex)?;
        let codex = stub(&bin, Kind::Codex)?;
        let freehand = stub(&bin, Kind::FreeHand)?;
        let agents = find_in(&[cwd.clone(), local, "bin".into(), bin, other], &home, &cwd);
        assert_eq!(agents.iter().map(|a| a.kind).collect::<Vec<_>>(), ORDER);
        assert_eq!(agents[0].path, codex);
        assert_eq!(agents[1].path, freehand);
        Ok(())
    }

    #[test]
    fn no_shell_fallback_or_non_executable_files() -> Result<()> {
        let root = tempfile::tempdir()?;
        let cwd = root.path().canonicalize()?;
        let bin = cwd.join("bin");
        fs::create_dir_all(&bin)?;
        fs::write(bin.join("codex.cmd"), "exit")?;
        fs::write(bin.join("freehand.bat"), "exit")?;
        fs::create_dir(bin.join(Kind::Pi.binary()))?;
        #[cfg(unix)]
        fs::write(bin.join("freehand"), "no exec bit")?;
        assert!(find_in(&[bin], &cwd, &cwd).is_empty());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn gui_finds_managed_launchers_and_node_without_a_login_shell() -> Result<()> {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir()?;
        let home = root.path().canonicalize()?;
        let bin = home.join(".local/bin");
        let pi = stub(&home.join(".pi/agent/bin"), Kind::Pi)?;
        let codex = stub(&bin, Kind::Codex)?;
        let freehand = stub(&home.join("miniconda3/bin"), Kind::FreeHand)?;
        symlink(pi, bin.join("pi"))?;
        let node = home.join(".nvm/versions/node/v24.12.0/bin");
        fs::create_dir_all(&node)?;
        let found = discover(&home);
        assert_eq!(
            found.iter().map(|a| &a.path).collect::<Vec<_>>(),
            [&codex, &freehand, &bin.join("pi")]
        );
        assert!(env::split_paths(&child_path(&home)?).any(|p| p == node));
        Ok(())
    }

    #[test]
    fn choice_is_separate_from_model_and_workspace_settings() -> Result<()> {
        let root = tempfile::tempdir()?;
        let db = Store::new(root.path().into(), root.path().join("data"))?;
        let original = db.config()?;
        let profile = json!({"model":"retained"});
        write_meta(&db.db()?, "advisor-v1", &profile)?;
        assert_eq!(preference(&db)?, None);
        for kind in ORDER {
            remember(&db, kind)?;
            assert_eq!(preference(&db)?, Some(kind));
        }
        write_meta(&db.db()?, PREFERENCE, &json!("/tmp/untrusted"))?;
        assert_eq!(preference(&db)?, None);
        assert_eq!(meta(&db.db()?, "advisor-v1", Value::Null)?, profile);
        assert_eq!(db.config()?, original);
        Ok(())
    }
}
