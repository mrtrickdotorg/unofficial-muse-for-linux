//! AppImage layout contract, shared by startup, the helper probe and the window.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub(crate) const GTK6: &str = "webkitgtk-6.0";
pub(crate) const GTK41: &str = "webkit2gtk-4.1";
pub(crate) const HELPERS: [&str; 3] = [
    "WebKitWebProcess",
    "WebKitNetworkProcess",
    "WebKitGPUProcess",
];
const MARKER: &str = ".muse-webkit-relative-v1";
pub(crate) static LIB: OnceLock<PathBuf> = OnceLock::new();

pub(crate) fn validate(exe: &Path, appdir: &Path) -> Result<PathBuf, String> {
    let root = appdir
        .canonicalize()
        .map_err(|e| format!("{}: {e}", appdir.display()))?;
    if exe != root.join("usr/bin/muse") {
        return Err(format!(
            "{} does not match APPDIR {}",
            exe.display(),
            root.display()
        ));
    }
    let lib = root.join("usr/lib");
    // The absolute path is passed in LD_LIBRARY_PATH (and bound by WebKit).
    // Reject path-list separators rather than resolving a different library dir.
    if !lib.to_str().is_some_and(|path| !path.contains([':', ';'])) {
        return Err(format!("unsupported library path: {}", lib.display()));
    }
    for dir in [&root, &root.join("usr"), &root.join("usr/bin"), &lib] {
        check_dir(dir)?;
    }
    check_file(&lib.join(MARKER), false)?;
    check_file(&root.join("usr/bin/muse-window"), true)?;
    for (engine, soname, injected) in [
        (
            GTK6,
            "libwebkitgtk-6.0.so.4",
            "libwebkitgtkinjectedbundle.so",
        ),
        (
            GTK41,
            "libwebkit2gtk-4.1.so.0",
            "libwebkit2gtkinjectedbundle.so",
        ),
    ] {
        let helpers = lib.join(engine);
        check_dir(&helpers)?;
        check_dir(&helpers.join("injected-bundle"))?;
        for helper in HELPERS {
            check_file(&helpers.join(helper), true)?;
        }
        check_file(&helpers.join("injected-bundle").join(injected), false)?;
        let library = lib.join(soname);
        // linuxdeploy may make the SONAME a symlink to a versioned DSO.
        let target = library
            .canonicalize()
            .map_err(|e| format!("{}: {e}", library.display()))?;
        if target.parent() != Some(lib.as_path()) {
            return Err(format!(
                "{} resolves outside the bundle library directory",
                library.display()
            ));
        }
        check_file(&target, false)?;
    }
    Ok(lib)
}

fn check_file(path: &Path, executable: bool) -> Result<(), String> {
    let metadata = fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mode = metadata.permissions().mode();
    if !metadata.is_file() || mode & 0o022 != 0 || (executable && mode & 0o111 == 0) {
        return Err(format!(
            "{} has an unsafe type or permissions",
            path.display()
        ));
    }
    Ok(())
}

fn check_dir(path: &Path) -> Result<(), String> {
    let metadata = fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !metadata.is_dir() || metadata.permissions().mode() & 0o022 != 0 {
        return Err(format!(
            "{} has an unsafe directory type or permissions",
            path.display()
        ));
    }
    Ok(())
}

pub(crate) fn injected_bundle(lib: &Path, engine: &str) -> PathBuf {
    lib.join(engine).join("injected-bundle")
}

pub(crate) fn appdir<'a>(
    appimage: bool,
    appdir: Option<&'a OsStr>,
    exe: &Path,
) -> Result<Option<&'a Path>, &'static str> {
    let root = appdir.filter(|value| !value.is_empty()).map(Path::new);
    if appimage {
        return root.map(Some).ok_or("AppImage launch is missing APPDIR");
    }
    // An extracted AppDir's AppRun has only APPDIR. APPDIR on its own is
    // also used by development tools, so do not treat a foreign root as ours.
    Ok(root.filter(|root| {
        root.canonicalize()
            .is_ok_and(|p| exe == p.join("usr/bin/muse"))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{DirBuilderExt, symlink};

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "muse-webkit-test-{}",
                fs::read_to_string("/proc/sys/kernel/random/uuid")
                    .unwrap()
                    .trim()
            ));
            fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
            let fixture = Self(path.canonicalize().unwrap());
            for file in [
                "usr/bin/muse",
                "usr/bin/muse-window",
                "usr/lib/libwebkitgtk-6.0.so.4",
                "usr/lib/libwebkit2gtk-4.1.so.0",
                "usr/lib/webkitgtk-6.0/injected-bundle/libwebkitgtkinjectedbundle.so",
                "usr/lib/webkit2gtk-4.1/injected-bundle/libwebkit2gtkinjectedbundle.so",
            ] {
                fixture.file(&fixture.0.join(file));
            }
            fixture.file(&fixture.lib().join(MARKER));
            for engine in [GTK6, GTK41] {
                for helper in HELPERS {
                    fixture.file(&fixture.lib().join(engine).join(helper));
                }
            }
            fixture
        }

        fn file(&self, path: &Path) {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, []).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }

        fn lib(&self) -> PathBuf {
            self.0.join("usr/lib")
        }

        fn validate(&self) -> Result<PathBuf, String> {
            validate(&self.0.join("usr/bin/muse"), &self.0)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn both_engines_pass_layout_validation() {
        let fixture = Fixture::new();
        assert_eq!(fixture.validate().unwrap(), fixture.lib());
        assert_eq!(
            injected_bundle(&fixture.lib(), GTK41),
            fixture.lib().join("webkit2gtk-4.1/injected-bundle")
        );
    }

    #[test]
    fn every_helper_is_required_in_both_engines() {
        let fixture = Fixture::new();
        for engine in [GTK6, GTK41] {
            for helper in HELPERS {
                let path = fixture.lib().join(engine).join(helper);
                fs::remove_file(&path).unwrap();
                assert!(fixture.validate().unwrap_err().contains(helper));
                fixture.file(&path);
            }
        }
    }

    #[test]
    fn linked_or_non_executable_helpers_are_rejected() {
        let fixture = Fixture::new();
        let helper = fixture.lib().join(GTK41).join(HELPERS[0]);
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(fixture.validate().unwrap_err().contains(HELPERS[0]));
        fs::remove_file(&helper).unwrap();
        symlink(fixture.lib().join(GTK6).join(HELPERS[0]), &helper).unwrap();
        assert!(fixture.validate().unwrap_err().contains(HELPERS[0]));
    }

    #[test]
    fn missing_packaging_marker_is_rejected() {
        let fixture = Fixture::new();
        fs::remove_file(fixture.lib().join(MARKER)).unwrap();
        assert!(fixture.validate().unwrap_err().contains(MARKER));
    }

    #[test]
    fn installed_apps_ignore_unrelated_appdir() {
        let fixture = Fixture::new();
        let installed = Path::new("/usr/bin/muse");
        assert_eq!(appdir(false, None, installed), Ok(None));
        assert_eq!(
            appdir(false, Some(fixture.0.as_os_str()), installed),
            Ok(None)
        );
        assert!(appdir(true, None, installed).is_err());
        assert!(validate(installed, &fixture.0).is_err());
        assert_eq!(
            appdir(
                false,
                Some(fixture.0.as_os_str()),
                &fixture.0.join("usr/bin/muse")
            ),
            Ok(Some(fixture.0.as_path()))
        );
    }
}
