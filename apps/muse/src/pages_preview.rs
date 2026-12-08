//! The one read-only export preview the command layer still opens.
//!
//! `WebRoutes`' space export answers by showing the service's HTML
//! (`space.preview`). The app process builds no window of its own anymore, so
//! the preview is written to a temporary file and handed to the seat's default
//! handler: the export is plain HTML, and the browser that opens it is the same
//! one a link in the feed would reach.

/// A space's exported HTML, opened in the seat's own handler.
///
/// The export can be a refusal (no HTML); there is nothing to show then, and
/// the command's JSON reply already carries the reason.
pub(crate) fn space_preview_window(name: &str, exported: &muse_account::SpaceExportAnswer) -> bool {
    let Some(html) = exported.html.as_deref() else {
        return false;
    };
    let slug: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let path = std::env::temp_dir().join(format!(
        "muse-space-preview-{}-{slug}.html",
        std::process::id()
    ));
    if std::fs::write(&path, html).is_err() {
        eprintln!("muse: space preview could not be written for {name}");
        return false;
    }
    let uri = format!("file://{}", path.display());
    match gio::AppInfo::launch_default_for_uri(&uri, None::<&gio::AppLaunchContext>) {
        Ok(()) => true,
        Err(error) => {
            eprintln!("muse: space preview for {name} did not open: {error}");
            false
        }
    }
}
