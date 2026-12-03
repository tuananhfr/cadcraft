//! Mends the shortcuts an update left dead.
//!
//! Up to now the installer's Start menu shortcut was an "advertised" one: instead of a path it carries a Windows Installer
//! descriptor (the product code, the feature and the component of the program). A shortcut pinned to the taskbar or to Start,
//! or dragged to the desktop, is a copy of it, descriptor and all. An update is a major upgrade: the new version has a new
//! product code and the old one is removed, so every such copy names a product that is no longer there and Windows answers
//! "The parameter is incorrect" (ERROR_INVALID_PARAMETER); people pin the program again and get a second icon, "… (2)".
//!
//! The installer now makes a plain shortcut (a path that stays the same from one version to the next); for the copies already
//! out there, [`mend_dead_shortcuts`] looks through the places the user's own shortcuts live (the desktop, the Start menu and
//! the taskbar's and Start's pins) and rewrites, in place, each one that is a dead copy of this program's shortcut into a
//! plain shortcut to the program: its name, its place among the pins and anything else in it stay as they are.
//!
//! A shortcut is this program's when its descriptor's component is the one Windows Installer says is installed at this
//! program's path (the component of the program's file, the same in every version); one whose product is still installed
//! works and is left alone, as is anything not understood. Nothing is ever deleted.

use std::path::{Path, PathBuf};

/// The 85 characters Windows Installer writes a packed GUID with, in the order of their value.
const PACKED: &[u8; 85] = b"!$%&'()*+,-.0123456789=?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[]^_`abcdefghijklmnopqrstuvwxyz{}~";

/// A GUID as Windows Installer packs it into a descriptor (20 characters: four 32-bit words, each five base-85 digits, the
/// lowest first), written out as `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`; none when it is not one.
pub fn unpack_guid(packed: &str) -> Option<String> {
    let chars = packed.as_bytes();
    if chars.len() != 20 {
        return None;
    }
    let mut words = [0u32; 4];
    for (word, digits) in words.iter_mut().zip(chars.chunks(5)) {
        let mut value: u64 = 0;
        for &c in digits.iter().rev() {
            let digit = PACKED.iter().position(|&p| p == c)?;
            value = value * 85 + digit as u64;
        }
        *word = u32::try_from(value).ok()?;
    }
    let mut bytes = [0u8; 16];
    for (at, word) in bytes.chunks_mut(4).zip(words) {
        at.copy_from_slice(&word.to_le_bytes());
    }
    let [a0, a1, a2, a3, b0, b1, c0, c1, d @ ..] = bytes;
    let data1 = u32::from_le_bytes([a0, a1, a2, a3]);
    let data2 = u16::from_le_bytes([b0, b1]);
    let data3 = u16::from_le_bytes([c0, c1]);
    Some(format!(
        "{{{data1:08X}-{data2:04X}-{data3:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]
    ))
}

/// What an advertised shortcut names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Descriptor {
    pub product: String,
    /// Empty when the product has one feature, which Windows Installer then leaves out.
    pub feature: String,
    /// The component whose file the shortcut opens; none when the descriptor leaves it to the feature.
    pub component: Option<String>,
}

/// Reads a Windows Installer descriptor: the packed product code, the feature's name, then `>` and the packed component
/// code, or `<` when there is no component.
pub fn parse_descriptor(text: &str) -> Option<Descriptor> {
    let text = text.trim_end_matches('\0');
    let product = unpack_guid(text.get(..20)?)?;
    let rest = text.get(20..)?;
    if let Some(at) = rest.find('>') {
        let component = unpack_guid(rest.get(at + 1..at + 21)?)?;
        Some(Descriptor { product, feature: rest.get(..at)?.to_string(), component: Some(component) })
    } else {
        let at = rest.find('<')?;
        Some(Descriptor { product, feature: rest.get(..at)?.to_string(), component: None })
    }
}

/// Whether a shortcut with a descriptor is a dead copy of this program's: its product is gone (`product_installed` false)
/// and its component is installed at `exe` (`component_at`, where Windows Installer says the component is).
pub fn is_dead_copy(product_installed: bool, component_at: Option<&Path>, exe: &Path) -> bool {
    !product_installed && component_at.is_some_and(|at| same_path(at, exe))
}

/// Two paths of Windows, compared as Windows does: without regard to case or to `/` against `\`.
fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    norm(a) == norm(b)
}

/// Rewrites every dead copy of the shortcut to `exe` (this program, as installed) among the user's shortcuts into a plain
/// shortcut to `exe`, and says which. Nothing to do off Windows.
pub fn mend_dead_shortcuts(exe: &Path) -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        win::mend(exe)
    }
    #[cfg(not(windows))]
    {
        let _ = exe;
        Vec::new()
    }
}

/// [`mend_dead_shortcuts`] over other folders: each with how many levels of its folders to look through too.
pub fn mend_dead_shortcuts_in(places: &[(PathBuf, usize)], exe: &Path) -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        win::mend_in(places, exe)
    }
    #[cfg(not(windows))]
    {
        let _ = (places, exe);
        Vec::new()
    }
}

/// [`mend_dead_shortcuts`] for the running program, on a thread of its own so the window does not wait for it.
pub fn mend_in_background() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::thread::Builder::new().name("shell-links".into()).spawn(move || mend_dead_shortcuts(&exe));
    }
}

/// The `.lnk` files in `dir` and, `depth` levels down, in its folders.
#[cfg_attr(not(windows), allow(dead_code))]
fn links(dir: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            if depth > 0 {
                links(&path, depth - 1, found);
            }
        } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) {
            found.push(path);
        }
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod win {
    //! The COM and Windows Installer calls. Each `unsafe` block is a call into Windows with arguments built right there:
    //! NUL-terminated wide strings that live across the call, buffers whose length is passed with them, a data block and a
    //! folder's path freed once, and COM objects released once, in Drop.
    use super::{is_dead_copy, links, parse_descriptor};
    use std::ffi::{OsStr, OsString, c_void};
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::{Path, PathBuf};
    use std::ptr::{NonNull, null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::System::ApplicationInstallationAndServicing::{
        INSTALLSTATE_DEFAULT, INSTALLSTATE_LOCAL, MsiLocateComponentW, MsiQueryProductStateW,
    };
    use windows_sys::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, STGM_READ,
    };
    use windows_sys::Win32::UI::Shell::{
        EXP_DARWIN_ID_SIG, EXP_DARWIN_LINK, FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_RoamingAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
        SLDF_HAS_DARWINID, ShellLink,
    };
    use windows_sys::core::{GUID, HRESULT, PCWSTR};

    const IID_ISHELLLINKW: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
    const IID_IPERSISTFILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);
    const IID_ISHELLLINKDATALIST: GUID = GUID::from_u128(0x45e2b4ae_b1c3_11d0_b92f_00a0c90312e1);

    type Method = usize;

    /// IUnknown's three methods, which every vtable below starts with.
    #[repr(C)]
    struct Unknown {
        query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
        add_ref: Method,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
    }

    /// IShellLinkW (shobjidl_core.h), in its order; only the methods called here are typed.
    #[repr(C)]
    struct ShellLinkVtbl {
        unknown: Unknown,
        get_path: Method,
        get_id_list: Method,
        set_id_list: Method,
        get_description: Method,
        set_description: Method,
        get_working_directory: Method,
        set_working_directory: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
        get_arguments: Method,
        set_arguments: Method,
        get_hotkey: Method,
        set_hotkey: Method,
        get_show_cmd: Method,
        set_show_cmd: Method,
        get_icon_location: Method,
        set_icon_location: unsafe extern "system" fn(*mut c_void, PCWSTR, i32) -> HRESULT,
        set_relative_path: Method,
        resolve: Method,
        set_path: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    }

    /// IPersistFile (objidl.h), after IPersist's GetClassID.
    #[repr(C)]
    struct PersistFileVtbl {
        unknown: Unknown,
        get_class_id: Method,
        is_dirty: Method,
        load: unsafe extern "system" fn(*mut c_void, PCWSTR, u32) -> HRESULT,
        save: unsafe extern "system" fn(*mut c_void, PCWSTR, i32) -> HRESULT,
    }

    /// IShellLinkDataList (shobjidl_core.h).
    #[repr(C)]
    struct DataListVtbl {
        unknown: Unknown,
        add_data_block: Method,
        copy_data_block: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> HRESULT,
        remove_data_block: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
        get_flags: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
        set_flags: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
    }

    /// A COM object held through its interface `V`, released once when dropped.
    struct Object<V> {
        raw: NonNull<c_void>,
        vtbl: std::marker::PhantomData<V>,
    }

    impl<V> Object<V> {
        /// Takes `raw`, a pointer COM handed out with a reference counted for it.
        fn take(raw: *mut c_void) -> Option<Object<V>> {
            NonNull::new(raw).map(|raw| Object { raw, vtbl: std::marker::PhantomData })
        }

        fn ptr(&self) -> *mut c_void {
            self.raw.as_ptr()
        }

        fn vtbl(&self) -> &V {
            // SAFETY: a COM object starts with its vtable's pointer, and V is the vtable of the interface it was asked for.
            unsafe { &**(self.raw.as_ptr() as *const *const V) }
        }

        fn unknown(&self) -> &Unknown {
            // SAFETY: every vtable starts with IUnknown's three methods.
            unsafe { &**(self.raw.as_ptr() as *const *const Unknown) }
        }

        /// The same object through another interface.
        fn cast<W>(&self, iid: &GUID) -> Option<Object<W>> {
            let mut out = null_mut();
            // SAFETY: QueryInterface on a live object, with an out pointer it fills with a counted reference.
            let hr = unsafe { (self.unknown().query_interface)(self.ptr(), iid, &mut out) };
            if hr < 0 { None } else { Object::take(out) }
        }
    }

    impl<V> Drop for Object<V> {
        fn drop(&mut self) {
            // SAFETY: the one reference this holder counted, released once.
            unsafe { (self.unknown().release)(self.ptr()) };
        }
    }

    fn ok(hr: HRESULT) -> Option<()> {
        (hr >= 0).then_some(())
    }

    /// A NUL-terminated wide string.
    fn wide(text: &OsStr) -> Vec<u16> {
        text.encode_wide().chain(std::iter::once(0)).collect()
    }

    /// COM on this thread, for as long as it is held.
    struct Com(bool);

    impl Com {
        fn init() -> Com {
            // SAFETY: no reserved pointer; the thread is the caller's own, and Drop undoes a successful call.
            Com(unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) } >= 0)
        }
    }

    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: balances the successful CoInitializeEx above, after every COM object was dropped.
                unsafe { CoUninitialize() }
            }
        }
    }

    pub fn mend(exe: &Path) -> Vec<PathBuf> {
        // The user's own shortcuts: the desktop, the Start menu, and the Quick Launch folder, whose "User Pinned\TaskBar" and
        // "User Pinned\StartMenu" hold the taskbar's and Start's pins. Everyone's desktop and Start menu belong to the
        // installer, which writes its own plain shortcuts there.
        let mut places = Vec::new();
        if let Some(desktop) = known(&FOLDERID_Desktop) {
            places.push((desktop, 0));
        }
        if let Some(programs) = known(&FOLDERID_Programs) {
            places.push((programs, 2));
        }
        if let Some(roaming) = known(&FOLDERID_RoamingAppData) {
            places.push((roaming.join("Microsoft").join("Internet Explorer").join("Quick Launch"), 3));
        }
        mend_in(&places, exe)
    }

    pub fn mend_in(places: &[(PathBuf, usize)], exe: &Path) -> Vec<PathBuf> {
        let com = Com::init();
        let mut found = Vec::new();
        for (dir, depth) in places {
            links(dir, *depth, &mut found);
        }
        let mended = found.into_iter().filter(|lnk| mend_one(lnk, exe).is_some_and(|m| m)).collect();
        drop(com);
        mended
    }

    fn known(id: &GUID) -> Option<PathBuf> {
        let mut path = null_mut();
        // SAFETY: a known folder's id, no token (the current user) and an out pointer; the string is freed once, below.
        let hr = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT as u32, null_mut(), &mut path) };
        let found = (hr >= 0 && !path.is_null()).then(|| {
            // SAFETY: SHGetKnownFolderPath returned a NUL-terminated string.
            let len = (0..).take_while(|&i| unsafe { *path.add(i) } != 0).count();
            // SAFETY: the `len` characters just counted.
            PathBuf::from(OsString::from_wide(unsafe { std::slice::from_raw_parts(path, len) }))
        });
        // SAFETY: the string SHGetKnownFolderPath allocated (or null), freed once.
        unsafe { CoTaskMemFree(path as *const c_void) };
        found
    }

    /// Where Windows Installer has `component` installed, when it is.
    fn locate(component: &str) -> Option<PathBuf> {
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let id = wide(OsStr::new(component));
        // SAFETY: the buffer and its length go together; Windows writes at most `len` characters and the length back.
        let state = unsafe { MsiLocateComponentW(id.as_ptr(), buf.as_mut_ptr(), &mut len) };
        let path = buf.get(..(len as usize).min(buf.len()))?;
        (state == INSTALLSTATE_LOCAL).then(|| PathBuf::from(OsString::from_wide(path)))
    }

    /// Rewrites `lnk` when it is a dead copy of the shortcut to `exe`: whether it did (none when Windows would not say).
    fn mend_one(lnk: &Path, exe: &Path) -> Option<bool> {
        let name = wide(lnk.as_os_str());
        let mut raw = null_mut();
        // SAFETY: the shell's own shortcut object, created in-process, asked for IShellLinkW into an out pointer.
        ok(unsafe { CoCreateInstance(&ShellLink, null_mut(), CLSCTX_INPROC_SERVER, &IID_ISHELLLINKW, &mut raw) })?;
        let link = Object::<ShellLinkVtbl>::take(raw)?;
        let file = link.cast::<PersistFileVtbl>(&IID_IPERSISTFILE)?;
        let data = link.cast::<DataListVtbl>(&IID_ISHELLLINKDATALIST)?;
        // SAFETY: the shortcut's path, NUL-terminated, read only.
        ok(unsafe { (file.vtbl().load)(file.ptr(), name.as_ptr(), STGM_READ) })?;
        let mut flags = 0u32;
        // SAFETY: an out pointer to a u32.
        ok(unsafe { (data.vtbl().get_flags)(data.ptr(), &mut flags) })?;
        if flags & SLDF_HAS_DARWINID as u32 == 0 {
            return Some(false);
        }
        let mut block = null_mut();
        // SAFETY: the out pointer receives a block Windows allocated with LocalAlloc, freed once below.
        let copied = unsafe { (data.vtbl().copy_data_block)(data.ptr(), EXP_DARWIN_ID_SIG, &mut block) };
        if copied < 0 || block.is_null() {
            return Some(false);
        }
        // SAFETY: a block copied for EXP_DARWIN_ID_SIG is an EXP_DARWIN_LINK; copied out unaligned, as Windows packs it.
        let darwin = unsafe { std::ptr::read_unaligned(block as *const EXP_DARWIN_LINK) };
        // SAFETY: the block CopyDataBlock allocated, freed once and not read after.
        unsafe { LocalFree(block) };
        let text = darwin.szwDarwinID;
        let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
        let Some(descriptor) = text.get(..end).and_then(|t| parse_descriptor(&String::from_utf16_lossy(t))) else {
            return Some(false);
        };
        let product = wide(OsStr::new(&descriptor.product));
        // SAFETY: a product code as a NUL-terminated wide string.
        let installed = unsafe { MsiQueryProductStateW(product.as_ptr()) } == INSTALLSTATE_DEFAULT;
        let at = descriptor.component.as_deref().and_then(locate);
        if !is_dead_copy(installed, at.as_deref(), exe) {
            return Some(false);
        }
        let target = wide(exe.as_os_str());
        let dir = exe.parent().map(|d| wide(d.as_os_str()));
        // SAFETY: plain calls on the object loaded above, with NUL-terminated strings that live across them; then saved over
        // the same file.
        unsafe {
            ok((data.vtbl().remove_data_block)(data.ptr(), EXP_DARWIN_ID_SIG))?;
            ok((data.vtbl().set_flags)(data.ptr(), flags & !(SLDF_HAS_DARWINID as u32)))?;
            ok((link.vtbl().set_path)(link.ptr(), target.as_ptr()))?;
            if let Some(dir) = &dir {
                ok((link.vtbl().set_working_directory)(link.ptr(), dir.as_ptr()))?;
            }
            ok((link.vtbl().set_icon_location)(link.ptr(), target.as_ptr(), 0))?;
            ok((file.vtbl().save)(file.ptr(), name.as_ptr(), 1))?;
        }
        Some(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The descriptor of UbotCheck 0.3.13's Start menu shortcut, as Windows keeps it, and what Windows Installer reads in it.
    const UBOTCHECK: &str = "xcemb}J&H=n}ub&IDCSX>3tROrRpVRF0.3{2g0wWn";

    #[test]
    fn a_packed_guid_reads_as_windows_installer_reads_it() {
        assert_eq!(unpack_guid("xcemb}J&H=n}ub&IDCSX").as_deref(), Some("{B3DD734A-A51E-459F-982D-740B6FD6EE96}"));
        assert_eq!(unpack_guid("3tROrRpVRF0.3{2g0wWn").as_deref(), Some("{E49406E4-499B-5EE6-A254-912ED0CE70D8}"));
        assert_eq!(unpack_guid("short"), None);
        assert_eq!(unpack_guid("xcemb}J&H=n}ub&IDCS<"), None, "not a packing character");
        assert_eq!(unpack_guid("~~~~~xcemb}J&H=n}ub&"), None, "past 32 bits");
    }

    #[test]
    fn a_descriptor_names_the_product_the_feature_and_the_component() {
        let d = parse_descriptor(UBOTCHECK).expect("UbotCheck's descriptor");
        assert_eq!(d.product, "{B3DD734A-A51E-459F-982D-740B6FD6EE96}");
        assert_eq!(d.feature, "");
        assert_eq!(d.component.as_deref(), Some("{E49406E4-499B-5EE6-A254-912ED0CE70D8}"));
        let named = parse_descriptor("xcemb}J&H=n}ub&IDCSXMain>3tROrRpVRF0.3{2g0wWn\0").expect("with a feature");
        assert_eq!((named.feature.as_str(), named.component.is_some()), ("Main", true));
        let bare = parse_descriptor("]w7W6Ep1-@z]f7dq1sqK<").expect("no component");
        assert_eq!(bare.component, None);
        assert_eq!(parse_descriptor("xcemb}J&H=n}ub&IDCSX>3tROr"), None, "cut short");
        assert_eq!(parse_descriptor("C:\\Program Files\\UbotCheck\\ubotcheck.exe"), None);
    }

    #[test]
    fn only_a_dead_copy_of_this_programs_shortcut_is_rewritten() {
        let exe = Path::new(r"C:\Program Files\UbotCheck\ubotcheck.exe");
        let here = Path::new(r"c:\program files\UbotCheck\UBOTCHECK.EXE");
        assert!(is_dead_copy(false, Some(here), exe), "the old version is gone and its component is this program");
        assert!(!is_dead_copy(true, Some(here), exe), "the product is installed: the shortcut works");
        assert!(!is_dead_copy(false, Some(Path::new(r"C:\Program Files\UbotSlab\ubotslab.exe")), exe), "another program's");
        assert!(!is_dead_copy(false, None, exe), "nothing says whose it is");
    }

    #[test]
    fn the_shortcuts_are_looked_for_the_given_depth_down() {
        let dir = std::env::temp_dir().join(format!("ubot-shell-links-{}", std::process::id()));
        let deep = dir.join("User Pinned").join("TaskBar");
        std::fs::create_dir_all(&deep).expect("folders");
        for f in [dir.join("a.lnk"), deep.join("b.LNK"), deep.join("c.txt")] {
            std::fs::write(f, b"").expect("file");
        }
        let mut found = Vec::new();
        links(&dir, 0, &mut found);
        assert_eq!(found.len(), 1);
        found.clear();
        links(&dir, 2, &mut found);
        assert_eq!(found.len(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }
}
