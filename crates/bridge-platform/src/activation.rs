//! Bounded Desktop activation. Never join input queues, capture input, change
//! another process's styles/enablement, or use a synchronous cross-thread show.
#[cfg(target_os = "macos")]
pub fn go_to_desktop(installation: &crate::DesktopInstallation) -> Result<(), String> {
    go_to_desktop_for_process(installation, None)
}

#[cfg(target_os = "macos")]
pub fn go_to_desktop_for_process(
    installation: &crate::DesktopInstallation,
    _process_id: Option<u32>,
) -> Result<(), String> {
    installation.validate()?;
    let status = std::process::Command::new("/usr/bin/open")
        .arg("-a")
        .arg(&installation.install_location)
        .status()
        .map_err(|_| "Could not focus Codex")?;
    if status.success() {
        Ok(())
    } else {
        Err("Codex activation unconfirmed".into())
    }
}
#[cfg(target_os = "macos")]
pub fn desktop_window_open(_: &crate::DesktopInstallation) -> Result<bool, String> {
    Err("macOS window presence has not been verified".into())
}
#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug)]
struct WindowFacts {
    official: bool,
    same_session: bool,
    main_frame: bool,
    visible: bool,
    cloaked: bool,
    owned: bool,
    tool: bool,
    hung: bool,
    minimized: bool,
    foreground: bool,
    width: u32,
    height: u32,
}

#[cfg(any(windows, test))]
impl WindowFacts {
    fn rank(self) -> Option<(bool, bool, u64)> {
        if !self.official
            || !self.same_session
            || !self.main_frame
            || !self.visible
            || self.cloaked
            || self.owned
            || self.tool
            || self.hung
            || (!self.minimized && (self.width < 320 || self.height < 200))
        {
            return None;
        }
        Some((
            self.foreground,
            !self.minimized,
            u64::from(self.width) * u64::from(self.height),
        ))
    }
}

#[cfg(any(windows, test))]
trait Activation {
    fn main_window(&mut self) -> Option<usize>;
    fn open_once(&mut self) -> Result<(), String>;
    fn prepare(&mut self, window: usize) -> Result<usize, String>;
    fn valid(&mut self, window: usize) -> bool;
    fn focus(&mut self, window: usize) -> bool;
    fn wait(&mut self, milliseconds: u64);
}

#[cfg(any(windows, test))]
fn handoff(activation: &mut impl Activation) -> Result<(), String> {
    let mut window = activation.main_window();
    if window.is_none() {
        activation.open_once()?;
        for _ in 0..80 {
            activation.wait(150);
            window = activation.main_window();
            if window.is_some() {
                break;
            }
        }
    }
    let window = window.ok_or(
        "Codex is opening. Keep this launcher open and try again when its window is ready.",
    )?;
    let window = activation.prepare(window)?;
    for _ in 0..4 {
        if !activation.valid(window) {
            return Err("Codex window closed while opening. Try again.".into());
        }
        if activation.focus(window) {
            return Ok(());
        }
        activation.wait(50);
    }
    Err("Codex is connected, but Windows did not allow foreground focus. The launcher remains open; select Codex to continue.".into())
}

#[cfg(windows)]
pub fn go_to_desktop(installation: &crate::DesktopInstallation) -> Result<(), String> {
    go_to_desktop_for_process(installation, None)
}

#[cfg(windows)]
pub fn go_to_desktop_for_process(
    installation: &crate::DesktopInstallation,
    process_id: Option<u32>,
) -> Result<(), String> {
    use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, GetForegroundWindow, GetLastActivePopup, GetWindowThreadProcessId,
        IsHungAppWindow, IsIconic, IsWindow, IsWindowVisible, SW_RESTORE, SetForegroundWindow,
        ShowWindowAsync,
    };
    struct Native<'a> {
        installation: &'a crate::DesktopInstallation,
        expected: std::path::PathBuf,
        process_id: Option<u32>,
    }
    impl Activation for Native<'_> {
        fn main_window(&mut self) -> Option<usize> {
            let window = find_main_window_for_process(&self.expected, true, self.process_id);
            (!window.is_null()).then_some(window as usize)
        }
        fn open_once(&mut self) -> Result<(), String> {
            // Package activation also restores the real window when the app
            // lives only in its tray. Never repeat an uncertain activation.
            std::process::Command::new("explorer.exe")
                .arg(format!("shell:AppsFolder\\{}", self.installation.aumid()?))
                .spawn()
                .map_err(|_| "Could not open Codex")?;
            Ok(())
        }
        fn prepare(&mut self, window: usize) -> Result<usize, String> {
            let mut hwnd = window as windows_sys::Win32::Foundation::HWND;
            let main_hwnd = hwnd;
            if !window_identity(hwnd, &self.expected) {
                return Err("Codex window changed while opening. Try again.".into());
            }
            unsafe {
                // Respect a native modal dialog instead of enabling a disabled
                // parent. No input queue attachment or foreign style mutation.
                if IsWindowEnabled(hwnd) == 0 {
                    let popup = GetLastActivePopup(hwnd);
                    if popup == hwnd
                        || !window_identity(popup, &self.expected)
                        || IsWindowVisible(popup) == 0
                        || IsWindowEnabled(popup) == 0
                        || IsHungAppWindow(popup) != 0
                    {
                        return Err(
                            "Codex is waiting for a dialog. Finish it before continuing.".into(),
                        );
                    }
                    hwnd = popup;
                }
                if hwnd == main_hwnd {
                    // Preserve the user's restored/arranged geometry. Only
                    // minimized windows are restored for a usable handoff.
                } else if IsIconic(hwnd) != 0 {
                    // A native modal popup must retain its own geometry.
                    ShowWindowAsync(hwnd, SW_RESTORE);
                } else {
                    // It is already visible; leave its native geometry alone.
                }
            }
            Ok(hwnd as usize)
        }
        fn valid(&mut self, window: usize) -> bool {
            let hwnd = window as windows_sys::Win32::Foundation::HWND;
            window_identity(hwnd, &self.expected)
                && unsafe {
                    IsWindow(hwnd) != 0 && IsWindowEnabled(hwnd) != 0 && IsHungAppWindow(hwnd) == 0
                }
        }
        fn focus(&mut self, window: usize) -> bool {
            let hwnd = window as windows_sys::Win32::Foundation::HWND;
            unsafe {
                if GetForegroundWindow() == hwnd {
                    return true;
                }
                let _ = SetForegroundWindow(hwnd);
                if GetForegroundWindow() == hwnd {
                    return true;
                }
                // Tauri invokes this on a worker without the foreground UI's
                // input queue. Join it only for the synchronous activation,
                // then detach on every path; never inject Alt or other keys.
                let foreground = GetForegroundWindow();
                if foreground.is_null() || IsHungAppWindow(foreground) != 0 {
                    return false;
                }
                let current = GetCurrentThreadId();
                let owner = GetWindowThreadProcessId(foreground, std::ptr::null_mut());
                let target = GetWindowThreadProcessId(hwnd, std::ptr::null_mut());
                let joined_owner =
                    owner != 0 && owner != current && AttachThreadInput(current, owner, 1) != 0;
                let joined_target = target != 0
                    && target != current
                    && target != owner
                    && AttachThreadInput(current, target, 1) != 0;
                BringWindowToTop(hwnd);
                let _ = SetForegroundWindow(hwnd);
                let focused = GetForegroundWindow() == hwnd;
                if joined_target {
                    AttachThreadInput(current, target, 0);
                }
                if joined_owner {
                    AttachThreadInput(current, owner, 0);
                }
                focused
            }
        }
        fn wait(&mut self, milliseconds: u64) {
            std::thread::sleep(std::time::Duration::from_millis(milliseconds));
        }
    }
    handoff(&mut Native {
        installation,
        expected: installation.executable()?,
        process_id,
    })
}

#[cfg(any(windows, test))]
pub(crate) fn same_executable(observed: &str, expected: &std::path::Path) -> bool {
    // AppX manifests use '/' while QueryFullProcessImageName uses '\'.
    // Normalize separators and the Win32 extended-path spelling only; do
    // not reduce identity to a basename or accept a different installation.
    fn normalize(path: &str) -> String {
        let path = path.replace('/', "\\");
        path.strip_prefix(r"\\?\")
            .unwrap_or(&path)
            .to_ascii_lowercase()
    }
    normalize(observed) == normalize(&expected.to_string_lossy())
}

#[cfg(windows)]
fn window_identity(hwnd: windows_sys::Win32::Foundation::HWND, expected: &std::path::Path) -> bool {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::{
            RemoteDesktop::ProcessIdToSessionId,
            Threading::{
                GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
                QueryFullProcessImageNameW,
            },
        },
        UI::WindowsAndMessaging::{GetWindowThreadProcessId, IsWindow},
    };
    unsafe {
        if IsWindow(hwnd) == 0 {
            return false;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        let mut session = u32::MAX;
        let mut current = u32::MAX;
        if ProcessIdToSessionId(pid, &mut session) == 0
            || ProcessIdToSessionId(GetCurrentProcessId(), &mut current) == 0
            || session != current
        {
            return false;
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return false;
        }
        let mut path = [0u16; 32768];
        let mut length = path.len() as u32;
        let official = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut length) != 0
            && same_executable(
                &String::from_utf16_lossy(&path[..length as usize]),
                expected,
            );
        CloseHandle(process);
        official
    }
}

#[cfg(windows)]
fn inspect_main_windows(
    expected: &std::path::Path,
    responsive: bool,
    process_id: Option<u32>,
) -> (
    windows_sys::Win32::Foundation::HWND,
    std::collections::BTreeMap<u32, usize>,
) {
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, RECT},
        Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        UI::WindowsAndMessaging::{
            EnumWindows, GW_OWNER, GWL_EXSTYLE, GetClassNameW, GetForegroundWindow, GetWindow,
            GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, IsHungAppWindow, IsIconic,
            IsWindowVisible, WS_EX_TOOLWINDOW,
        },
    };
    struct Search<'a> {
        expected: &'a std::path::Path,
        hwnd: HWND,
        rank: Option<(bool, bool, u64)>,
        responsive: bool,
        counts: std::collections::BTreeMap<u32, usize>,
        foreground: bool,
        process_id: Option<u32>,
    }
    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> i32 {
        // The callback does no messaging to the foreign process. A hung app
        // cannot block Bridge's UI thread or its other windows.
        unsafe {
            let search = &mut *(data as *mut Search<'_>);
            if !window_identity(hwnd, search.expected) {
                return 1;
            }
            let mut class = [0u16; 128];
            let length = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
            let mut rect = RECT::default();
            if GetWindowRect(hwnd, &mut rect) == 0 {
                return 1;
            }
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if search.process_id.is_some_and(|expected| expected != pid) {
                return 1;
            }
            let mut cloaked = 0u32;
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED as u32,
                (&mut cloaked as *mut u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
            let facts = WindowFacts {
                official: true,
                same_session: true,
                main_frame: length > 0
                    && String::from_utf16_lossy(&class[..length as usize]) == "Chrome_WidgetWin_1",
                visible: IsWindowVisible(hwnd) != 0,
                cloaked: cloaked != 0,
                owned: !GetWindow(hwnd, GW_OWNER).is_null(),
                tool: GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0,
                hung: search.responsive && IsHungAppWindow(hwnd) != 0,
                minimized: IsIconic(hwnd) != 0,
                foreground: GetForegroundWindow() == hwnd,
                width: (rect.right - rect.left).unsigned_abs(),
                height: (rect.bottom - rect.top).unsigned_abs(),
            };
            if let Some(rank) = facts.rank() {
                *search.counts.entry(pid).or_default() += 1;
                search.foreground |= facts.foreground;
                if search.rank.is_none_or(|best| rank > best) {
                    search.hwnd = hwnd;
                    search.rank = Some(rank);
                }
            }
            1
        }
    }
    let mut search = Search {
        expected,
        hwnd: std::ptr::null_mut(),
        rank: None,
        responsive,
        counts: Default::default(),
        foreground: false,
        process_id,
    };
    unsafe {
        EnumWindows(Some(visit), (&mut search as *mut Search<'_>) as LPARAM);
    }
    // With several windows, prefer the foreground frame through `rank`, then
    // the largest visible official frame. Windows can deny foreground changes
    // even when the target is valid; that must not force a manual selection.
    (search.hwnd, search.counts)
}

#[cfg(windows)]
fn find_main_window(
    expected: &std::path::Path,
    responsive: bool,
) -> windows_sys::Win32::Foundation::HWND {
    inspect_main_windows(expected, responsive, None).0
}
#[cfg(windows)]
fn find_main_window_for_process(
    expected: &std::path::Path,
    responsive: bool,
    process_id: Option<u32>,
) -> windows_sys::Win32::Foundation::HWND {
    inspect_main_windows(expected, responsive, process_id).0
}
#[cfg(windows)]
pub fn desktop_window_count(installation: &crate::DesktopInstallation) -> Result<usize, String> {
    Ok(desktop_window_counts(installation)?.values().sum())
}

/// Count exact official main frames per process without reading titles or content.
#[cfg(windows)]
pub fn desktop_window_counts(
    installation: &crate::DesktopInstallation,
) -> Result<std::collections::BTreeMap<u32, usize>, String> {
    Ok(inspect_main_windows(&installation.executable()?, false, None).1)
}

/// Read-only window presence, including minimized or unresponsive windows.
/// A surviving Electron background process is not proof of an open Desktop UI.
#[cfg(windows)]
pub fn desktop_window_open(installation: &crate::DesktopInstallation) -> Result<bool, String> {
    Ok(!find_main_window(&installation.executable()?, false).is_null())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn main() -> WindowFacts {
        WindowFacts {
            official: true,
            same_session: true,
            main_frame: true,
            visible: true,
            cloaked: false,
            owned: false,
            tool: false,
            hung: false,
            minimized: false,
            foreground: false,
            width: 1200,
            height: 800,
        }
    }
    #[test]
    fn manifest_and_native_path_spellings_match_without_accepting_another_installation() {
        let expected = std::path::Path::new(
            r"C:\Program Files\WindowsApps\OpenAI.Codex_version\app/ChatGPT.exe",
        );
        for observed in [
            r"C:\Program Files\WindowsApps\OpenAI.Codex_version\app\ChatGPT.exe",
            r"c:\program files\windowsapps\openai.codex_version\APP\CHATGPT.EXE",
            r"\\?\C:\Program Files\WindowsApps\OpenAI.Codex_version\app\ChatGPT.exe",
        ] {
            assert!(same_executable(observed, expected));
        }
        for observed in [
            r"C:\Other\app\ChatGPT.exe",
            r"C:\Program Files\WindowsApps\OpenAI.Codex_other\app\ChatGPT.exe",
            r"C:\Program Files\WindowsApps\OpenAI.Codex_version\app\ChatGPT.exe.old",
        ] {
            assert!(!same_executable(observed, expected));
        }
    }
    #[test]
    fn rejects_foreign_auxiliary_invisible_cloaked_hung_and_small_windows() {
        let valid = main();
        for invalid in [
            WindowFacts {
                official: false,
                ..valid
            },
            WindowFacts {
                same_session: false,
                ..valid
            },
            WindowFacts {
                main_frame: false,
                ..valid
            },
            WindowFacts {
                visible: false,
                ..valid
            },
            WindowFacts {
                cloaked: true,
                ..valid
            },
            WindowFacts {
                owned: true,
                ..valid
            },
            WindowFacts {
                tool: true,
                ..valid
            },
            WindowFacts {
                hung: true,
                ..valid
            },
            WindowFacts {
                width: 1,
                height: 1,
                ..valid
            },
        ] {
            assert!(invalid.rank().is_none(), "{invalid:?}");
        }
        assert!(valid.rank().is_some());
    }
    #[test]
    fn minimized_frame_remains_eligible_and_current_window_wins_over_larger_background_frame() {
        let valid = main();
        let minimized = WindowFacts {
            minimized: true,
            width: 160,
            height: 28,
            ..valid
        };
        assert!(minimized.rank().is_some());
        assert!(valid.rank() > minimized.rank());
        assert!(
            WindowFacts {
                foreground: true,
                width: 500,
                height: 400,
                ..valid
            }
            .rank()
                > valid.rank()
        );
    }
    #[derive(Default)]
    struct Fake {
        visible_after: usize,
        scans: usize,
        opens: usize,
        focus_after: usize,
        focuses: usize,
        vanish: bool,
        dialog_error: bool,
        maximized: usize,
        waited: u64,
    }
    impl Activation for Fake {
        fn main_window(&mut self) -> Option<usize> {
            self.scans += 1;
            (self.scans > self.visible_after).then_some(42)
        }
        fn open_once(&mut self) -> Result<(), String> {
            self.opens += 1;
            Ok(())
        }
        fn prepare(&mut self, window: usize) -> Result<usize, String> {
            if self.dialog_error {
                Err("Finish dialog".into())
            } else {
                Ok(window)
            }
        }
        fn valid(&mut self, _: usize) -> bool {
            !self.vanish
        }
        fn focus(&mut self, _: usize) -> bool {
            self.focuses += 1;
            self.focuses > self.focus_after
        }
        fn wait(&mut self, ms: u64) {
            self.waited += ms;
        }
    }
    #[test]
    fn open_visible_minimized_or_background_handoff_does_not_launch_again() {
        for delay in [0, 1, 2, 3] {
            let mut fake = Fake {
                focus_after: delay,
                ..Fake::default()
            };
            handoff(&mut fake).unwrap();
            assert_eq!(fake.opens, 0);
            assert_eq!(fake.focuses, delay + 1);
        }
    }
    #[test]
    fn hidden_closed_or_slow_start_activates_once_then_observes_readiness() {
        for delay in [1, 4, 80] {
            let mut fake = Fake {
                visible_after: delay,
                ..Fake::default()
            };
            handoff(&mut fake).unwrap();
            assert_eq!(fake.opens, 1);
            assert!(fake.waited <= 12000);
        }
        let mut fake = Fake {
            visible_after: 100,
            ..Fake::default()
        };
        assert!(handoff(&mut fake).is_err());
        assert_eq!(fake.opens, 1);
        assert_eq!(fake.focuses, 0);
        assert_eq!(fake.waited, 12000);
    }
    #[test]
    fn disappearing_frame_or_blocked_dialog_never_relaunch_or_claim_success() {
        for mut fake in [
            Fake {
                vanish: true,
                ..Fake::default()
            },
            Fake {
                dialog_error: true,
                ..Fake::default()
            },
        ] {
            assert!(handoff(&mut fake).is_err());
            assert_eq!(fake.opens, 0);
            assert_eq!(fake.maximized, 0);
            assert!(fake.focuses <= 4);
            assert!(fake.waited <= 200);
        }
        let mut focus_denied = Fake {
            focus_after: 100,
            ..Fake::default()
        };
        assert!(handoff(&mut focus_denied).is_err());
        assert_eq!(focus_denied.opens, 0);
        assert_eq!(focus_denied.maximized, 0);
    }
}
