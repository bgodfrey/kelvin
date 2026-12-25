// Port of KiCad 10.0.8 thirdparty/3dxware_sdk/src/navlib_stub.c (the loader that finds the 3Dconnexion library at run time and resolves NlCreate, NlClose and NlWriteValue).

use std::ffi::{CString, c_void};

use super::abi::{Close, Create, Write};

#[cfg(windows)]
const SYSTEM_LIBRARY: Option<&str> = Some("TDxNavLib.dll");
#[cfg(target_os = "macos")]
const SYSTEM_LIBRARY: Option<&str> = Some("/Library/Frameworks/3DconnexionNavlib.framework/3DconnexionNavlib");
#[cfg(not(any(windows, target_os = "macos")))]
const SYSTEM_LIBRARY: Option<&str> = None;

pub struct Library {
    _module: Module,
    pub create: Create,
    pub close: Close,
    pub write: Write,
}

#[cfg(windows)]
mod os {
    use std::ffi::{CString, c_void};
    use std::os::windows::ffi::OsStrExt;

    use windows_sys::Win32::Foundation::FreeLibrary;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    pub fn open(path: &str) -> *mut c_void {
        let wide: Vec<u16> = std::ffi::OsStr::new(path).encode_wide().chain(Some(0)).collect();
        unsafe { LoadLibraryW(wide.as_ptr()) }
    }

    pub fn symbol(module: *mut c_void, name: &CString) -> *mut c_void {
        unsafe { GetProcAddress(module, name.as_ptr().cast()).map_or(std::ptr::null_mut(), |function| function as *mut c_void) }
    }

    pub fn close(module: *mut c_void) {
        unsafe {
            FreeLibrary(module);
        }
    }
}

#[cfg(not(windows))]
mod os {
    use std::ffi::{CString, c_char, c_int, c_void};

    unsafe extern "C" {
        fn dlopen(path: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(module: *mut c_void, name: *const c_char) -> *mut c_void;
        fn dlclose(module: *mut c_void) -> c_int;
    }

    const RTLD_NOW: c_int = 2;

    pub fn open(path: &str) -> *mut c_void {
        let Ok(path) = CString::new(path) else { return std::ptr::null_mut() };
        unsafe { dlopen(path.as_ptr(), RTLD_NOW) }
    }

    pub fn symbol(module: *mut c_void, name: &CString) -> *mut c_void {
        unsafe { dlsym(module, name.as_ptr()) }
    }

    pub fn close(module: *mut c_void) {
        unsafe {
            dlclose(module);
        }
    }
}

pub struct Module(*mut c_void);

unsafe impl Send for Module {}
unsafe impl Sync for Module {}

impl Module {
    pub fn open(path: &str) -> Result<Module, String> {
        let module = os::open(path);
        if module.is_null() { Err(format!("{path} is not installed")) } else { Ok(Module(module)) }
    }

    pub fn symbol<T: Copy>(&self, name: &str) -> Option<T> {
        assert_eq!(std::mem::size_of::<T>(), std::mem::size_of::<*mut c_void>());
        let name = CString::new(name).ok()?;
        let found = os::symbol(self.0, &name);
        (!found.is_null()).then(|| unsafe { std::mem::transmute_copy::<*mut c_void, T>(&found) })
    }
}

impl Drop for Module {
    fn drop(&mut self) {
        os::close(self.0);
    }
}

impl Library {
    pub fn system() -> Result<Library, String> {
        let path = SYSTEM_LIBRARY.ok_or_else(|| "this system has no 3Dconnexion navigation library".to_owned())?;
        Library::open(path)
    }

    pub fn open(path: &str) -> Result<Library, String> {
        let module = Module::open(path)?;
        let entries = (|| Some((module.symbol::<Create>("NlCreate")?, module.symbol::<Close>("NlClose")?, module.symbol::<Write>("NlWriteValue")?)))();
        let (create, close, write) = entries.ok_or_else(|| format!("{path} lacks an entry point of the navlib interface"))?;
        Ok(Library { _module: module, create, close, write })
    }

    #[cfg(test)]
    pub fn symbol<T: Copy>(&self, name: &str) -> Option<T> {
        self._module.symbol(name)
    }
}
