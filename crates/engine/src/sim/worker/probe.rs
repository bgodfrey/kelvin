use std::time::Duration;

use serde_json::{Value, json};

fn told<T>(result: std::io::Result<T>) -> Value {
    match result {
        Ok(_) => json!({ "done": true }),
        Err(error) => json!({ "done": false, "error": error.to_string() }),
    }
}

#[cfg(windows)]
fn share() -> Vec<&'static str> {
    use std::ptr::null;
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
    use windows_sys::Win32::System::Memory::{CreateFileMappingW, PAGE_READWRITE};
    use windows_sys::Win32::System::Pipes::CreateNamedPipeW;
    use windows_sys::Win32::System::Threading::CreateEventW;

    let named = |name: &str| name.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let event = unsafe { CreateEventW(null(), 1, 0, named("Local\\kelvin-probe-event").as_ptr()) };
    let memory = unsafe { CreateFileMappingW(INVALID_HANDLE_VALUE, null(), PAGE_READWRITE, 0, 4096, named("Local\\kelvin-probe-memory").as_ptr()) };
    let pipe = unsafe { CreateNamedPipeW(named(r"\\.\pipe\kelvin-probe").as_ptr(), PIPE_ACCESS_DUPLEX, 0, 1, 512, 512, 0, null()) };
    [("event", !event.is_null()), ("memory", !memory.is_null()), ("pipe", pipe != INVALID_HANDLE_VALUE)].into_iter().filter(|(_, made)| *made).map(|(name, _)| name).collect()
}

#[cfg(unix)]
fn share() -> Vec<&'static str> {
    const NAME: &std::ffi::CStr = c"/kelvin-probe";
    let made = unsafe {
        [
            ("memory", libc::shm_open(NAME.as_ptr(), libc::O_CREAT | libc::O_RDWR, 0o600) >= 0),
            ("semaphore", libc::sem_open(NAME.as_ptr(), libc::O_CREAT, 0o600, 0) != libc::SEM_FAILED),
            ("System V memory", libc::shmat(libc::shmget(0x6b65_6c76, 4096, libc::IPC_CREAT | 0o600), std::ptr::null(), 0) as isize != -1),
            ("System V semaphore", libc::semop(libc::semget(0x6b65_6c76, 1, libc::IPC_CREAT | 0o600), &mut libc::sembuf { sem_num: 0, sem_op: 1, sem_flg: 0 }, 1) == 0),
        ]
    };
    made.into_iter().filter(|(_, made)| *made).map(|(name, _)| name).collect()
}

#[cfg(windows)]
fn libraries() -> Vec<String> {
    use windows_sys::Win32::System::ProcessStatus::{K32EnumProcessModules, K32GetModuleFileNameExW};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    let mut modules = [std::ptr::null_mut(); 512];
    let mut size = 0;
    unsafe { K32EnumProcessModules(GetCurrentProcess(), modules.as_mut_ptr(), std::mem::size_of_val(&modules) as u32, &mut size) };
    let count = size as usize / std::mem::size_of_val(&modules[0]);
    let name = |module| {
        let mut text = [0u16; 1024];
        let length = unsafe { K32GetModuleFileNameExW(GetCurrentProcess(), module, text.as_mut_ptr(), text.len() as u32) };
        String::from_utf16_lossy(&text[..length as usize])
    };
    modules[..count.min(modules.len())].iter().copied().map(name).collect()
}

pub fn run(name: &str, args: &Value) -> Option<Value> {
    let at = args["at"].as_str().unwrap_or_default();
    Some(match name.strip_prefix("probe.")? {
        "read" => told(std::fs::read(at)),
        "list" => told(std::fs::read_dir(at)),
        "write" => told(std::fs::write(at, "written")),
        "start" => told(std::process::Command::new(at).arg(args["with"].as_str().unwrap_or_default()).status()),
        "connect" => told(std::net::TcpStream::connect(at)),
        "listen" => told(std::net::TcpListener::bind("127.0.0.1:0")),
        "share" => {
            let made = share();
            json!({ "done": !made.is_empty(), "made": made })
        }
        #[cfg(windows)]
        "libraries" => json!(libraries()),
        "env" => json!(std::env::vars_os().map(|(name, value)| format!("{}={}", name.to_string_lossy(), value.to_string_lossy())).collect::<Vec<_>>()),
        "hang" => loop {
            std::thread::sleep(Duration::from_secs(1));
        },
        _ => return None,
    })
}
