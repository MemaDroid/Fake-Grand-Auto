use std::ffi::{c_void, OsStr};
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use windows::{
    core::{Error, PCWSTR},
    Win32::{
        Foundation::{E_FAIL, E_POINTER, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Gdi,
        System::{Com::*, LibraryLoader},
        UI::WindowsAndMessaging::{self, MSG, PM_REMOVE, WNDCLASSW},
    },
};

#[repr(C)]
#[derive(Clone, Copy)]
struct GuidValue {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

const IUNKNOWN: GuidValue = GuidValue {
    data1: 0x00000000,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};
const ENVIRONMENT_COMPLETED: GuidValue = GuidValue {
    data1: 0x4e8a3389,
    data2: 0xc9d8,
    data3: 0x4bd2,
    data4: [0xb6, 0xb5, 0x12, 0x4f, 0xee, 0x6c, 0xc1, 0x4d],
};
const CONTROLLER_COMPLETED: GuidValue = GuidValue {
    data1: 0x6c4819f3,
    data2: 0xc9b7,
    data3: 0x4260,
    data4: [0x81, 0x27, 0xc9, 0xf5, 0xbd, 0xe7, 0xf6, 0x8c],
};

type Completion = Box<dyn FnOnce(i32, *mut c_void) + Send>;
type CreateEnvironment = unsafe extern "system" fn(*const u16, *const u16, *const c_void, *mut c_void) -> i32;

#[link(name = "kernel32")]
extern "system" {
    fn FreeLibrary(module: windows::Win32::Foundation::HMODULE) -> i32;
}

#[repr(C)]
struct CallbackVtbl {
    query_interface: unsafe extern "system" fn(*mut Callback, *const GuidValue, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut Callback) -> u32,
    release: unsafe extern "system" fn(*mut Callback) -> u32,
    invoke: unsafe extern "system" fn(*mut Callback, i32, *mut c_void) -> i32,
}

#[repr(C)]
struct Callback {
    vtbl: *const CallbackVtbl,
    ref_count: AtomicUsize,
    interface: GuidValue,
    completion: Mutex<Option<Completion>>,
}

unsafe extern "system" fn query_interface(this: *mut Callback, iid: *const GuidValue, result: *mut *mut c_void) -> i32 {
    if result.is_null() {
        return E_POINTER.0;
    }
    *result = ptr::null_mut();
    if iid.is_null() {
        return E_POINTER.0;
    }
    let requested = &*iid;
    if !same_guid(requested, &IUNKNOWN) && !same_guid(requested, &(*this).interface) {
        return E_FAIL.0;
    }
    (*this).ref_count.fetch_add(1, Ordering::Relaxed);
    *result = this.cast();
    0
}

unsafe extern "system" fn add_ref(this: *mut Callback) -> u32 {
    (*this).ref_count.fetch_add(1, Ordering::Relaxed).saturating_add(1) as u32
}

unsafe extern "system" fn release(this: *mut Callback) -> u32 {
    let remaining = (*this).ref_count.fetch_sub(1, Ordering::Release);
    if remaining == 1 {
        std::sync::atomic::fence(Ordering::Acquire);
        drop(Box::from_raw(this));
        0
    } else {
        (remaining - 1) as u32
    }
}

unsafe extern "system" fn invoke(this: *mut Callback, code: i32, value: *mut c_void) -> i32 {
    let completion = match (*this).completion.lock() {
        Ok(mut slot) => slot.take(),
        Err(error) => error.into_inner().take(),
    };
    if let Some(completion) = completion {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| completion(code, value)));
    }
    0
}

static CALLBACK_VTBL: CallbackVtbl = CallbackVtbl { query_interface, add_ref, release, invoke };

impl Callback {
    fn new(interface: GuidValue, completion: Completion) -> *mut Self {
        Box::into_raw(Box::new(Self {
            vtbl: &CALLBACK_VTBL,
            ref_count: AtomicUsize::new(1),
            interface,
            completion: Mutex::new(Some(completion)),
        }))
    }
}

fn same_guid(left: &GuidValue, right: &GuidValue) -> bool {
    left.data1 == right.data1 && left.data2 == right.data2 && left.data3 == right.data3 && left.data4 == right.data4
}

unsafe fn retain_raw(value: *mut c_void) {
    let vtbl = *(value as *const *const c_void) as *const *const c_void;
    let function: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*vtbl.add(1));
    function(value);
}

fn webview_error(code: i32, operation: &str) -> String {
    match code as u32 {
        0x80070002 | 0x80040154 => format!("{operation}: Microsoft Edge WebView2 Runtime не установлен"),
        _ => format!("{operation}: 0x{:08X}", code as u32),
    }
}

struct ComObject(*mut c_void);

impl ComObject {
    fn from_raw(value: usize) -> Result<Self, String> {
        if value == 0 { Err(E_POINTER.to_string()) } else { Ok(Self(value as *mut c_void)) }
    }

    fn check(code: i32, operation: &str) -> Result<(), String> {
        if code < 0 { Err(webview_error(code, operation)) } else { Ok(()) }
    }

    fn release(&self) {
        unsafe {
            let vtbl = *(self.0 as *const *const c_void) as *const *const c_void;
            let function: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*vtbl.add(2));
            function(self.0);
        }
    }

    fn create_controller(&self, hwnd: HWND, handler: *mut c_void) -> Result<(), String> {
        unsafe {
            let vtbl = *(self.0 as *const *const c_void) as *const *const c_void;
            let function: unsafe extern "system" fn(*mut c_void, HWND, *mut c_void) -> i32 =
                std::mem::transmute(*vtbl.add(3));
            Self::check(function(self.0, hwnd, handler), "WebView2 не создал контроллер")
        }
    }

    fn set_visible(&self, visible: bool) -> Result<(), String> {
        unsafe {
            let vtbl = *(self.0 as *const *const c_void) as *const *const c_void;
            let function: unsafe extern "system" fn(*mut c_void, i32) -> i32 = std::mem::transmute(*vtbl.add(4));
            Self::check(function(self.0, visible as i32), "WebView2 не показал плеер")
        }
    }

    fn set_bounds(&self, bounds: RECT) -> Result<(), String> {
        unsafe {
            let vtbl = *(self.0 as *const *const c_void) as *const *const c_void;
            let function: unsafe extern "system" fn(*mut c_void, RECT) -> i32 = std::mem::transmute(*vtbl.add(6));
            Self::check(function(self.0, bounds), "WebView2 не изменил размер")
        }
    }

    fn close(&self) {
        unsafe {
            let vtbl = *(self.0 as *const *const c_void) as *const *const c_void;
            let function: unsafe extern "system" fn(*mut c_void) -> i32 = std::mem::transmute(*vtbl.add(24));
            let _ = function(self.0);
        }
    }

    fn core_webview(&self) -> Result<Self, String> {
        let mut value = ptr::null_mut();
        unsafe {
            let vtbl = *(self.0 as *const *const c_void) as *const *const c_void;
            let function: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 =
                std::mem::transmute(*vtbl.add(25));
            Self::check(function(self.0, &mut value), "WebView2 не создал интерфейс")?;
        }
        if value.is_null() { Err(E_POINTER.to_string()) } else { Ok(Self(value)) }
    }

    fn settings(&self) -> Result<Self, String> {
        let mut value = ptr::null_mut();
        unsafe {
            let vtbl = *(self.0 as *const *const c_void) as *const *const c_void;
            let function: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 =
                std::mem::transmute(*vtbl.add(3));
            Self::check(function(self.0, &mut value), "WebView2 не открыл настройки")?;
        }
        if value.is_null() { Err(E_POINTER.to_string()) } else { Ok(Self(value)) }
    }

    fn set_flag(&self, index: usize, value: bool) -> Result<(), String> {
        unsafe {
            let vtbl = *(self.0 as *const *const c_void) as *const *const c_void;
            let function: unsafe extern "system" fn(*mut c_void, i32) -> i32 =
                std::mem::transmute(*vtbl.add(index));
            Self::check(function(self.0, value as i32), "WebView2 не применил настройки")
        }
    }

    fn navigate(&self, url: *const u16) -> Result<(), String> {
        unsafe {
            let vtbl = *(self.0 as *const *const c_void) as *const *const c_void;
            let function: unsafe extern "system" fn(*mut c_void, *const u16) -> i32 =
                std::mem::transmute(*vtbl.add(5));
            Self::check(function(self.0, url), "WebView2 не открыл видео")
        }
    }
}

impl Drop for ComObject {
    fn drop(&mut self) {
        if !self.0.is_null() {
            self.release();
        }
    }
}

struct WebViewLibrary {
    module: windows::Win32::Foundation::HMODULE,
    create_environment: CreateEnvironment,
}

impl WebViewLibrary {
    fn load() -> Result<Self, String> {
        let mut last_error = None;
        for path in loader_paths() {
            let name: Vec<u16> = OsStr::new(&path).encode_wide().chain(Some(0)).collect();
            let module = match unsafe { LibraryLoader::LoadLibraryW(PCWSTR(name.as_ptr())) } {
                Ok(module) => module,
                Err(error) => {
                    last_error = Some(error.to_string());
                    continue;
                }
            };
            let create_environment = match unsafe {
                LibraryLoader::GetProcAddress(module, windows::core::s!("CreateCoreWebView2EnvironmentWithOptions"))
            } {
                Some(function) if function as usize != 0 => unsafe {
                    std::mem::transmute::<usize, CreateEnvironment>(function as usize)
                },
                _ => {
                    last_error = Some(format!("{} не содержит CreateCoreWebView2EnvironmentWithOptions", path.display()));
                    unsafe { FreeLibrary(module); }
                    continue;
                }
            };
            return Ok(Self { module, create_environment });
        }
        Err(match last_error {
            Some(error) => format!("Не удалось загрузить WebView2: {error}"),
            None => "WebView2 Loader не найден. Установите Microsoft Edge WebView2 Runtime рядом с игрой или повторите установку FGA".to_owned(),
        })
    }

    fn environment(&self) -> Result<ComObject, String> {
        let (tx, rx) = mpsc::channel();
        let callback = Callback::new(ENVIRONMENT_COMPLETED, Box::new(move |code, value| {
            let result = if code < 0 {
                Err(code)
            } else if value.is_null() {
                Err(E_POINTER.0)
            } else {
                unsafe { retain_raw(value); }
                Ok(value as usize)
            };
            let _ = tx.send(result);
        }));
        let code = unsafe { (self.create_environment)(ptr::null(), ptr::null(), ptr::null(), callback.cast()) };
        unsafe { release(callback) };
        ComObject::check(code, "WebView2 не запустил окружение")?;
        wait_for_callback(rx, "окружение WebView2").and_then(ComObject::from_raw)
    }
}

impl Drop for WebViewLibrary {
    fn drop(&mut self) {
        if self.module.0 != 0 {
            unsafe { FreeLibrary(self.module); }
        }
    }
}

fn loader_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for root in std::env::current_exe().ok().and_then(|path| path.parent().map(PathBuf::from)).into_iter()
        .chain(std::env::current_dir().ok())
    {
        for relative in ["WebView2Loader.dll", "assets/webview2/WebView2Loader.dll"] {
            let path = root.join(relative);
            if path.is_file() && !paths.contains(&path) {
                paths.push(path);
            }
        }
    }
    let mut runtime_roots = Vec::new();
    for variable in ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(root) = std::env::var_os(variable).map(PathBuf::from) {
            runtime_roots.push(root.join("Microsoft/EdgeWebView/Application"));
        }
    }
    for root in runtime_roots {
        let loader = root.join("WebView2Loader.dll");
        if loader.is_file() && !paths.contains(&loader) {
            paths.push(loader);
        }
        let Ok(entries) = std::fs::read_dir(&root) else { continue };
        let mut versions: Vec<PathBuf> = entries.filter_map(Result::ok)
            .map(|entry| entry.path().join("WebView2Loader.dll"))
            .filter(|path| path.is_file())
            .collect();
        versions.sort();
        versions.reverse();
        for path in versions {
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
    }
    paths
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WindowsAndMessaging::WM_DESTROY => {
            WindowsAndMessaging::PostQuitMessage(0);
            LRESULT(0)
        }
        WindowsAndMessaging::WM_SIZE => {
            let value = WindowsAndMessaging::GetWindowLongPtrW(hwnd, WindowsAndMessaging::GWLP_USERDATA) as usize;
            if value != 0 {
                let mut bounds = RECT::default();
                if WindowsAndMessaging::GetClientRect(hwnd, &mut bounds).is_ok() {
                    let controller = &*(value as *const ComObject);
                    let _ = controller.set_bounds(bounds);
                }
            }
            LRESULT(0)
        }
        _ => WindowsAndMessaging::DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

struct ComSession;

impl Drop for ComSession {
    fn drop(&mut self) {
        unsafe { CoUninitialize(); }
    }
}

fn wait_for_callback(rx: Receiver<Result<usize, i32>>, operation: &str) -> Result<usize, String> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        match rx.try_recv() {
            Ok(Ok(value)) => return Ok(value),
            Ok(Err(code)) => return Err(webview_error(code, operation)),
            Err(mpsc::TryRecvError::Disconnected) => return Err(format!("{operation} не ответил")),
            Err(mpsc::TryRecvError::Empty) => {}
        }
        if Instant::now() >= deadline {
            return Err(format!("{operation} не ответил за 20 секунд"));
        }
        unsafe {
            let mut message = MSG::default();
            let mut received = false;
            while WindowsAndMessaging::PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                received = true;
                if message.message == WindowsAndMessaging::WM_QUIT {
                    return Err(format!("{operation} прерван закрытием окна"));
                }
                let _ = WindowsAndMessaging::TranslateMessage(&message);
                WindowsAndMessaging::DispatchMessageW(&message);
            }
            if !received {
                thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

fn wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain(Some(0)).collect()
}

pub(crate) fn launch(video: &crate::guide::GuideVideo, port: u16) -> Result<(), String> {
    let library = WebViewLibrary::load()?;
    let guide_window;
    let mut registered = false;
    let result = unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().map_err(|error| error.to_string())?;
        let _com = ComSession;
        let class_name = wide(OsStr::new("FGA Guide WebView"));
        let title = wide(OsStr::new(&format!("FGA — {}", video.name)));
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        if WindowsAndMessaging::RegisterClassW(&class) == 0 {
            if Error::from_win32().code().0 != 1410 {
                return Err(Error::from_win32().to_string());
            }
        } else {
            registered = true;
        }
        let instance: HINSTANCE = LibraryLoader::GetModuleHandleW(None).map_err(|error| error.to_string())?.into();
        let hwnd = WindowsAndMessaging::CreateWindowExW(
            Default::default(),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            WindowsAndMessaging::WS_OVERLAPPEDWINDOW,
            WindowsAndMessaging::CW_USEDEFAULT,
            WindowsAndMessaging::CW_USEDEFAULT,
            1100,
            720,
            None,
            None,
            instance,
            None,
        );
        if hwnd == HWND::default() {
            return Err(Error::from_win32().to_string());
        }
        guide_window = hwnd;
        let environment = library.environment()?;
        let (tx, rx) = mpsc::channel();
        let callback = Callback::new(CONTROLLER_COMPLETED, Box::new(move |code, value| {
            let result = if code < 0 {
                Err(code)
            } else if value.is_null() {
                Err(E_POINTER.0)
            } else {
                retain_raw(value);
                Ok(value as usize)
            };
            let _ = tx.send(result);
        }));
        let controller_result = environment.create_controller(hwnd, callback.cast());
        release(callback);
        controller_result?;
        let controller = Box::new(wait_for_callback(rx, "контроллер WebView2").and_then(ComObject::from_raw)?);
        let controller_ptr = Box::as_ref(&controller) as *const ComObject;
        WindowsAndMessaging::SetWindowLongPtrW(hwnd, WindowsAndMessaging::GWLP_USERDATA, controller_ptr as isize);
        let setup = (|| -> Result<(), String> {
            let mut bounds = RECT::default();
            WindowsAndMessaging::GetClientRect(hwnd, &mut bounds).map_err(|error| error.to_string())?;
            controller.set_bounds(bounds)?;
            controller.set_visible(true)?;
            let webview = controller.core_webview()?;
            let settings = webview.settings()?;
            settings.set_flag(12, false)?;
            settings.set_flag(14, false)?;
            let url: Vec<u16> = format!("http://127.0.0.1:{port}/").encode_utf16().chain(Some(0)).collect();
            webview.navigate(url.as_ptr())?;
            Ok(())
        })();
        if setup.is_err() {
            WindowsAndMessaging::SetWindowLongPtrW(hwnd, WindowsAndMessaging::GWLP_USERDATA, 0);
            controller.close();
            setup?;
        }
        let _ = WindowsAndMessaging::ShowWindow(hwnd, WindowsAndMessaging::SW_SHOW);
        let _ = Gdi::UpdateWindow(hwnd);
        let mut message = MSG::default();
        let mut message_error = None;
        loop {
            let status = WindowsAndMessaging::GetMessageW(&mut message, None, 0, 0).0;
            if status == -1 {
                message_error = Some(Error::from_win32().to_string());
                break;
            }
            if status == 0 {
                break;
            }
            let _ = WindowsAndMessaging::TranslateMessage(&message);
            WindowsAndMessaging::DispatchMessageW(&mut message);
        }
        WindowsAndMessaging::SetWindowLongPtrW(hwnd, WindowsAndMessaging::GWLP_USERDATA, 0);
        controller.close();
        if let Some(error) = message_error { Err(error) } else { Ok(()) }
    };
    let _ = unsafe { WindowsAndMessaging::DestroyWindow(guide_window) };
    if registered {
        unsafe {
            let name = wide(OsStr::new("FGA Guide WebView"));
            let instance: HINSTANCE = match LibraryLoader::GetModuleHandleW(None) {
                Ok(module) => module.into(),
                Err(_) => Default::default(),
            };
            let _ = WindowsAndMessaging::UnregisterClassW(PCWSTR(name.as_ptr()), instance);
        }
    }
    result
}
