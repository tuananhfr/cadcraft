//! Which controls the External References palette shows for its host: where saved paths can't be
//! followed on disk (the web), the ones that read files give way to Choose file…
//! ([`crate::xref_pick`]), and the actions on the drawing in memory stay.

use cadcraft_engine::cmd::registry::{CommandStatus, Target, option_status_on};

use crate::CadApp;

/// What the palette's host can do with xref files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Host {
    /// The host has a picker for an xref's file.
    pub can_pick: bool,
    /// Saved paths are followed on disk (Reload, Path, Attach and Open work).
    pub disk: bool,
    /// The host has a picker for an image file (Attach Image... starts IMAGEATTACH with it).
    pub images: bool,
}

impl Host {
    pub(crate) fn of(app: &CadApp) -> Self {
        let disk = option_status_on("-xref", "reload", Target::current()) == CommandStatus::Available;
        Host { can_pick: app.services.pick_xref_file.is_some(), disk, images: app.services.pick_open_kind.is_some() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Control {
    /// The Attach menu ([`attach_menu`]).
    Attach,
    ReloadAll,
    ChooseFile,
    /// Reload from the saved path, or (without a disk) from a picked file.
    Reload,
    Unload,
    Detach,
    Bind,
    Insert,
    Open,
}

/// What the Attach menu attaches, in AutoCAD's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AttachKind {
    Dwg,
    Image,
    Dwf,
    Dgn,
    Pdf,
    PointCloud,
    CoordinationModel,
}

impl AttachKind {
    pub(crate) const ALL: [AttachKind; 7] = [Self::Dwg, Self::Image, Self::Dwf, Self::Dgn, Self::Pdf, Self::PointCloud, Self::CoordinationModel];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Dwg => crate::tl!("Attach DWG..."),
            Self::Image => crate::tl!("Attach Image..."),
            Self::Dwf => crate::tl!("Attach DWF..."),
            Self::Dgn => crate::tl!("Attach DGN..."),
            Self::Pdf => crate::tl!("Attach PDF..."),
            Self::PointCloud => crate::tl!("Attach Point Cloud..."),
            Self::CoordinationModel => crate::tl!("Attach Coordination Model..."),
        }
    }
}

/// The Attach menu's entries and whether each works here. DWF, DGN and PDF underlays, point
/// clouds and coordination models can't be shown yet: they are listed, greyed out.
pub(crate) fn attach_menu(host: Host) -> Vec<(AttachKind, bool)> {
    AttachKind::ALL
        .into_iter()
        .map(|k| {
            let on = match k {
                AttachKind::Dwg => host.disk || host.can_pick,
                AttachKind::Image => host.images,
                _ => false,
            };
            (k, on)
        })
        .collect()
}

/// The buttons above the list. Without a disk, Attach DWG... picks the file to attach.
pub(crate) fn toolbar(host: Host) -> Vec<Control> {
    let mut out = Vec::new();
    if attach_menu(host).iter().any(|(_, on)| *on) {
        out.push(Control::Attach);
    }
    if host.disk {
        out.push(Control::ReloadAll);
    }
    out
}

/// The selected xref's buttons, in order, for an xref with palette status `status`.
pub(crate) fn row(host: Host, status: &str) -> Vec<Control> {
    let loaded = matches!(status, "Loaded" | "Unreferenced");
    let mut out = Vec::new();
    if crate::xref_pick::offers_file(host.can_pick, status) {
        out.push(Control::ChooseFile);
    }
    if host.disk || (host.can_pick && !loaded) {
        out.push(Control::Reload);
    }
    out.extend([Control::Unload, Control::Detach, Control::Bind, Control::Insert]);
    if host.disk {
        out.push(Control::Open);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use Control::*;

    const DESKTOP: Host = Host { can_pick: false, disk: true, images: true };
    const WEB: Host = Host { can_pick: true, disk: false, images: true };

    #[test]
    fn the_desktop_palette_is_unchanged() {
        assert_eq!(toolbar(DESKTOP), [Attach, ReloadAll]);
        for status in ["Loaded", "Unreferenced", "Unloaded", "Not Found", "Unresolved", "Not loaded"] {
            assert_eq!(row(DESKTOP, status), [Reload, Unload, Detach, Bind, Insert, Open], "{status}");
        }
    }

    #[test]
    fn the_web_palette_picks_files_instead_of_reading_saved_paths() {
        assert_eq!(toolbar(WEB), [Attach]);
        for status in ["Not Found", "Unresolved"] {
            assert_eq!(row(WEB, status), [ChooseFile, Reload, Unload, Detach, Bind, Insert], "{status}");
        }
        // Unloaded comes back only from a picked file there.
        assert_eq!(row(WEB, "Unloaded"), [Reload, Unload, Detach, Bind, Insert]);
        for status in ["Loaded", "Unreferenced"] {
            assert_eq!(row(WEB, status), [Unload, Detach, Bind, Insert], "{status}");
        }
    }

    #[test]
    fn without_a_picker_or_a_disk_only_the_in_memory_actions_remain() {
        let none = Host { can_pick: false, disk: false, images: false };
        assert!(toolbar(none).is_empty());
        assert!(attach_menu(none).iter().all(|(_, on)| !on));
        assert_eq!(row(none, "Not Found"), [Unload, Detach, Bind, Insert]);
    }

    #[test]
    fn a_desktop_host_with_a_picker_adds_choose_file_for_missing_xrefs() {
        let both = Host { can_pick: true, disk: true, images: true };
        assert_eq!(row(both, "Not Found"), [ChooseFile, Reload, Unload, Detach, Bind, Insert, Open]);
        assert_eq!(row(both, "Loaded"), [Reload, Unload, Detach, Bind, Insert, Open]);
    }

    #[test]
    fn the_attach_menu_lists_every_kind_and_offers_dwg_and_images() {
        let kinds: Vec<AttachKind> = attach_menu(DESKTOP).iter().map(|(k, _)| *k).collect();
        assert_eq!(kinds, AttachKind::ALL);
        for host in [DESKTOP, WEB] {
            let on: Vec<AttachKind> = attach_menu(host).into_iter().filter(|(_, on)| *on).map(|(k, _)| k).collect();
            assert_eq!(on, [AttachKind::Dwg, AttachKind::Image]);
        }
        // A host with only an image picker still gets the menu, with Attach DWG... greyed out.
        let images = Host { can_pick: false, disk: false, images: true };
        assert_eq!(toolbar(images), [Attach]);
        assert_eq!(attach_menu(images).first(), Some(&(AttachKind::Dwg, false)));
    }
}
