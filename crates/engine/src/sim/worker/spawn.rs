use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

pub struct Pipes {
    pub to: File,
    pub from: File,
}

struct Folder(PathBuf);

impl Folder {
    fn new() -> io::Result<Folder> {
        let path = std::env::temp_dir().join(format!("kelvin-sim-{}-{}", std::process::id(), crate::kiid::Kiid::random()));
        #[cfg_attr(windows, allow(unused_mut))]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&path)?;
        let folder = Folder(path.canonicalize()?);
        for name in [".spiceinit", "spinit"] {
            std::fs::write(folder.0.join(name), "")?;
        }
        Ok(folder)
    }

    fn plain(&self) -> PathBuf {
        let text = self.0.to_string_lossy();
        PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.0) {
            eprintln!("kelvin: the simulation folder {} stays: {error}", self.0.display());
        }
    }
}

fn environment(folder: &Path, variables: &[(String, String)]) -> Vec<(String, std::ffi::OsString)> {
    let own = ["HOME", "USERPROFILE", "LOCALAPPDATA", "TMPDIR", "TEMP", "TMP", "SPICE_SCRIPTS"].map(|name| (name.to_string(), folder.as_os_str().to_owned()));
    let system = ["SystemRoot", "SystemDrive"].into_iter().filter_map(|name| Some((name.to_string(), std::env::var_os(name)?)));
    own.into_iter().chain(system).chain(variables.iter().map(|(name, value)| (name.clone(), value.into()))).collect()
}

pub fn start(program: &Path, library: &Path, variables: &[(String, String)], memory: u64) -> io::Result<(Child, Pipes)> {
    let folder = Folder::new()?;
    let place = folder.plain();
    let environment = environment(&place, variables);
    system::start(program, library, &place, environment, memory).map(|(process, pipes)| (Child { process, _folder: folder }, pipes))
}

impl Drop for system::Process {
    fn drop(&mut self) {
        self.kill();
    }
}

pub struct Child {
    process: system::Process,
    _folder: Folder,
}

impl Child {
    pub fn stop(&self) {
        self.process.stop();
    }

    pub fn kill(&self) {
        self.process.kill();
    }

    pub fn over(&self, memory: u64) -> bool {
        self.process.over(memory)
    }

    pub fn hit_memory(&self, memory: u64) -> bool {
        self.process.hit_memory(memory)
    }
}

pub use system::pipes_of_worker;

#[cfg(unix)]
mod system {
    use super::*;
    use std::ffi::OsString;
    use std::os::fd::{FromRawFd, IntoRawFd, OwnedFd};
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicI32, Ordering};
    use std::sync::{Mutex, MutexGuard, PoisonError};
    use std::time::Duration;

    pub struct Process {
        child: Mutex<std::process::Child>,
        id: u32,
        signal: AtomicI32,
    }

    pub(super) fn start(program: &Path, library: &Path, folder: &Path, environment: Vec<(String, OsString)>, memory: u64) -> io::Result<(Process, Pipes)> {
        let mut command = Command::new(program);
        command.arg(crate::sim::worker::ARGUMENT).arg(library).arg(memory.to_string()).current_dir(folder).env_clear().envs(environment);
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
        let (Some(to), Some(from)) = (child.stdin.take(), child.stdout.take()) else { return Err(io::ErrorKind::BrokenPipe.into()) };
        let id = child.id();
        Ok((Process { child: Mutex::new(child), id, signal: AtomicI32::new(0) }, Pipes { to: File::from(OwnedFd::from(to)), from: File::from(OwnedFd::from(from)) }))
    }

    impl Process {
        fn stopped(&self) -> MutexGuard<'_, std::process::Child> {
            let mut child = self.child.lock().unwrap_or_else(PoisonError::into_inner);
            if !matches!(child.try_wait(), Ok(Some(_))) {
                unsafe { libc::kill(self.id as libc::pid_t, libc::SIGKILL) };
            }
            child
        }

        pub fn stop(&self) {
            drop(self.stopped());
        }

        pub fn kill(&self) {
            match self.stopped().wait() {
                Ok(status) => self.signal.store(status.signal().unwrap_or(0), Ordering::Relaxed),
                Err(error) => eprintln!("kelvin: the simulation worker was not collected: {error}"),
            }
        }

        #[cfg(target_os = "macos")]
        pub fn over(&self, memory: u64) -> bool {
            let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
            let asked = unsafe { libc::proc_pid_rusage(self.id as libc::c_int, libc::RUSAGE_INFO_V4, (&raw mut info).cast::<libc::rusage_info_t>()) };
            asked == 0 && info.ri_phys_footprint > memory
        }

        #[cfg(not(target_os = "macos"))]
        pub fn over(&self, _memory: u64) -> bool {
            false
        }

        pub fn hit_memory(&self, _memory: u64) -> bool {
            self.signal.load(Ordering::Relaxed) == libc::SIGABRT
        }
    }

    fn checked(result: libc::c_int) -> io::Result<libc::c_int> {
        if result < 0 { Err(io::Error::last_os_error()) } else { Ok(result) }
    }

    fn end_with_the_editor() -> io::Result<()> {
        let editor = unsafe { libc::getppid() };
        std::thread::Builder::new()
            .spawn(move || {
                while unsafe { libc::getppid() } == editor {
                    std::thread::sleep(Duration::from_millis(500));
                }
                unsafe { libc::_exit(3) };
            })
            .map(drop)
    }

    pub fn pipes_of_worker(words: &[String]) -> io::Result<(File, File)> {
        let [memory] = words else { return Err(io::ErrorKind::InvalidInput.into()) };
        let memory: libc::rlim_t = memory.parse().map_err(|_| io::ErrorKind::InvalidInput)?;
        let (from, to) = unsafe { (checked(libc::dup(0))?, checked(libc::dup(1))?) };
        let nothing = File::options().read(true).write(true).open("/dev/null")?.into_raw_fd();
        for standard in 0..3 {
            checked(unsafe { libc::dup2(nothing, standard) })?;
        }
        let open: Vec<libc::c_int> = std::fs::read_dir("/dev/fd")?.flatten().filter_map(|entry| entry.file_name().to_str()?.parse().ok()).collect();
        for other in open.into_iter().filter(|fd| *fd > 2 && *fd != from && *fd != to) {
            unsafe { libc::close(other) };
        }
        // Forced by macOS: it refuses every RLIMIT_DATA, so the app watches the memory there.
        let limits = [(libc::RLIMIT_CORE, 0), (libc::RLIMIT_DATA, memory)];
        for (what, most) in limits.into_iter().take(if cfg!(target_os = "macos") { 1 } else { 2 }) {
            checked(unsafe { libc::setrlimit(what, &libc::rlimit { rlim_cur: most, rlim_max: most }) })?;
        }
        unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 10) };
        end_with_the_editor()?;
        Ok(unsafe { (File::from_raw_fd(from), File::from_raw_fd(to)) })
    }
}

#[cfg(windows)]
mod system {
    use super::*;
    use std::ffi::{OsStr, OsString, c_void};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, LUID, SetHandleInformation};
    use windows_sys::Win32::Security::{
        CreateRestrictedToken, CreateWellKnownSid, DISABLE_MAX_PRIVILEGE, DuplicateTokenEx, GetTokenInformation, LUID_AND_ATTRIBUTES, PSID, SECURITY_ATTRIBUTES, SID_AND_ATTRIBUTES, SecurityImpersonation,
        TOKEN_ADJUST_DEFAULT, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_GROUPS, TOKEN_IMPERSONATE, TOKEN_INFORMATION_CLASS, TOKEN_PRIVILEGES, TOKEN_QUERY, TOKEN_USER, TokenGroups, TokenImpersonation,
        TokenPrivileges, TokenUser, WinNullSid,
    };
    use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
    use windows_sys::Win32::System::JobObjects::{
        CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_JOB_MEMORY, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_UILIMIT_DESKTOP, JOB_OBJECT_UILIMIT_DISPLAYSETTINGS, JOB_OBJECT_UILIMIT_EXITWINDOWS, JOB_OBJECT_UILIMIT_GLOBALATOMS, JOB_OBJECT_UILIMIT_HANDLES, JOB_OBJECT_UILIMIT_READCLIPBOARD, JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS, JOB_OBJECT_UILIMIT_WRITECLIPBOARD,
        JOBOBJECT_BASIC_UI_RESTRICTIONS, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicUIRestrictions, JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
    };
    use windows_sys::Win32::System::Pipes::CreatePipe;
    use windows_sys::Win32::System::Threading::{
        CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW, DETACHED_PROCESS, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess,
        InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST, OpenProcessToken, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES,
        STARTUPINFOEXW, SetThreadToken, UpdateProcThreadAttribute, WaitForSingleObject,
    };

    const LONGEST_END: u32 = 5000;
    const SCREEN_LIMITS: u32 = JOB_OBJECT_UILIMIT_DESKTOP | JOB_OBJECT_UILIMIT_DISPLAYSETTINGS | JOB_OBJECT_UILIMIT_EXITWINDOWS | JOB_OBJECT_UILIMIT_GLOBALATOMS | JOB_OBJECT_UILIMIT_HANDLES | JOB_OBJECT_UILIMIT_READCLIPBOARD | JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS | JOB_OBJECT_UILIMIT_WRITECLIPBOARD;

    pub struct Process {
        job: OwnedHandle,
        program: OwnedHandle,
    }

    fn checked(result: i32) -> io::Result<()> {
        if result == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
    }

    fn owned(handle: HANDLE) -> OwnedHandle {
        unsafe { OwnedHandle::from_raw_handle(handle) }
    }

    struct Attributes(Vec<u64>);

    impl Attributes {
        fn new(count: u32) -> io::Result<Attributes> {
            let mut size = 0;
            unsafe { InitializeProcThreadAttributeList(null_mut(), count, 0, &mut size) };
            let mut room = vec![0u64; size.div_ceil(8)];
            checked(unsafe { InitializeProcThreadAttributeList(room.as_mut_ptr().cast(), count, 0, &mut size) })?;
            Ok(Attributes(room))
        }

        fn list(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
            self.0.as_mut_ptr().cast()
        }

        fn set(&mut self, attribute: u32, handles: &[HANDLE]) -> io::Result<()> {
            checked(unsafe { UpdateProcThreadAttribute(self.list(), 0, attribute as usize, handles.as_ptr().cast(), std::mem::size_of_val(handles), null_mut(), null()) })
        }
    }

    impl Drop for Attributes {
        fn drop(&mut self) {
            unsafe { DeleteProcThreadAttributeList(self.list()) };
        }
    }

    fn wide(text: &OsStr) -> Vec<u16> {
        text.encode_wide().chain([0]).collect()
    }

    fn quoted(word: &OsStr) -> io::Result<Vec<u16>> {
        let units: Vec<u16> = word.encode_wide().collect();
        if units.contains(&u16::from(b'"')) || units.last() == Some(&u16::from(b'\\')) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok([&[u16::from(b'"')], units.as_slice(), &[u16::from(b'"')]].concat())
    }

    fn block(mut variables: Vec<(String, OsString)>) -> Vec<u16> {
        variables.sort_by_key(|(name, _)| name.to_uppercase());
        let mut block: Vec<u16> = variables.iter().flat_map(|(name, value)| name.encode_utf16().chain([u16::from(b'=')]).chain(value.encode_wide()).chain([0]).collect::<Vec<_>>()).collect();
        block.push(0);
        block
    }

    fn about(token: &OwnedHandle, what: TOKEN_INFORMATION_CLASS) -> io::Result<Vec<u64>> {
        let mut size = 0;
        unsafe { GetTokenInformation(token.as_raw_handle(), what, null_mut(), 0, &mut size) };
        let mut room = vec![0u64; (size as usize).div_ceil(8)];
        checked(unsafe { GetTokenInformation(token.as_raw_handle(), what, room.as_mut_ptr().cast(), size, &mut size) })?;
        Ok(room)
    }

    struct Tokens {
        locked: OwnedHandle,
        loading: OwnedHandle,
    }

    fn tokens() -> io::Result<Tokens> {
        let mut own: HANDLE = null_mut();
        checked(unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY | TOKEN_ADJUST_DEFAULT, &mut own) })?;
        let own = owned(own);
        let (user, groups, privileges) = (about(&own, TokenUser)?, about(&own, TokenGroups)?, about(&own, TokenPrivileges)?);
        let user = unsafe { (*user.as_ptr().cast::<TOKEN_USER>()).User };
        let groups = unsafe {
            let list = groups.as_ptr().cast::<TOKEN_GROUPS>();
            std::slice::from_raw_parts((&raw const (*list).Groups).cast::<SID_AND_ATTRIBUTES>(), (*list).GroupCount as usize)
        };
        let privileges: Vec<LUID_AND_ATTRIBUTES> = unsafe {
            let list = privileges.as_ptr().cast::<TOKEN_PRIVILEGES>();
            std::slice::from_raw_parts((&raw const (*list).Privileges).cast::<LUID_AND_ATTRIBUTES>(), (*list).PrivilegeCount as usize)
        }
        .iter()
        .map(|held| LUID_AND_ATTRIBUTES { Luid: LUID { ..held.Luid }, Attributes: 0 })
        .collect();
        const INTEGRITY: u32 = 0x20;
        let named = |sid: PSID| SID_AND_ATTRIBUTES { Sid: sid, Attributes: 0 };
        let everyone: Vec<SID_AND_ATTRIBUTES> = std::iter::once(user.Sid).chain(groups.iter().filter(|group| group.Attributes & INTEGRITY == 0).map(|group| group.Sid)).map(named).collect();

        let mut nobody = [0u64; 9];
        let mut size = std::mem::size_of_val(&nobody) as u32;
        checked(unsafe { CreateWellKnownSid(WinNullSid, null_mut(), nobody.as_mut_ptr().cast(), &mut size) })?;
        let nobody = [named(nobody.as_mut_ptr().cast())];
        let mut locked: HANDLE = null_mut();
        checked(unsafe { CreateRestrictedToken(own.as_raw_handle(), 0, everyone.len() as u32, everyone.as_ptr(), privileges.len() as u32, privileges.as_ptr(), 1, nobody.as_ptr(), &mut locked) })?;
        let locked = owned(locked);

        let mut same: HANDLE = null_mut();
        checked(unsafe { CreateRestrictedToken(own.as_raw_handle(), DISABLE_MAX_PRIVILEGE, 0, null(), 0, null(), everyone.len() as u32, everyone.as_ptr(), &mut same) })?;
        let same = owned(same);
        let mut loading: HANDLE = null_mut();
        checked(unsafe { DuplicateTokenEx(same.as_raw_handle(), TOKEN_IMPERSONATE | TOKEN_QUERY, null(), SecurityImpersonation, TokenImpersonation, &mut loading) })?;
        Ok(Tokens { locked, loading: owned(loading) })
    }

    fn job(memory: u64) -> io::Result<OwnedHandle> {
        let job = unsafe { CreateJobObjectW(null(), null()) };
        checked(i32::from(!job.is_null()))?;
        let job = owned(job);
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_ACTIVE_PROCESS | JOB_OBJECT_LIMIT_JOB_MEMORY | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
        limits.BasicLimitInformation.ActiveProcessLimit = 1;
        limits.JobMemoryLimit = memory as usize;
        let screen = JOBOBJECT_BASIC_UI_RESTRICTIONS { UIRestrictionsClass: SCREEN_LIMITS };
        checked(unsafe { SetInformationJobObject(job.as_raw_handle(), JobObjectExtendedLimitInformation, (&raw const limits).cast(), std::mem::size_of_val(&limits) as u32) })?;
        checked(unsafe { SetInformationJobObject(job.as_raw_handle(), JobObjectBasicUIRestrictions, (&raw const screen).cast(), std::mem::size_of_val(&screen) as u32) })?;
        Ok(job)
    }

    fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
        let (mut read, mut write): (HANDLE, HANDLE) = (null_mut(), null_mut());
        checked(unsafe { CreatePipe(&mut read, &mut write, null(), 0) })?;
        Ok((owned(read), owned(write)))
    }

    pub(super) fn start(program: &Path, library: &Path, folder: &Path, environment: Vec<(String, OsString)>, memory: u64) -> io::Result<(Process, Pipes)> {
        let (tokens, job) = (tokens()?, job(memory)?);
        let ((worker_from, to), (from, worker_to)) = (pipe()?, pipe()?);
        let inherited = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: null_mut(), bInheritHandle: 1 };
        let nothing = unsafe { CreateFileW(wide(OsStr::new("NUL")).as_ptr(), GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, &inherited, OPEN_EXISTING, 0, null_mut()) };
        checked(i32::from(nothing != INVALID_HANDLE_VALUE))?;
        let nothing = owned(nothing);
        for handle in [&worker_from, &worker_to] {
            checked(unsafe { SetHandleInformation(handle.as_raw_handle(), HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) })?;
        }
        let handles = [worker_from.as_raw_handle(), worker_to.as_raw_handle(), nothing.as_raw_handle()];
        let jobs = [job.as_raw_handle()];
        let mut attributes = Attributes::new(2)?;
        attributes.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &handles)?;
        attributes.set(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;
        let mut info: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
        info.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
        info.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        (info.StartupInfo.hStdInput, info.StartupInfo.hStdOutput, info.StartupInfo.hStdError) = (handles[2], handles[2], handles[2]);
        info.lpAttributeList = attributes.list();
        let numbers = [handles[0], handles[1]].map(|handle| OsString::from((handle as usize).to_string()));
        let words = [program.as_os_str(), OsStr::new(crate::sim::worker::ARGUMENT), library.as_os_str(), &numbers[0], &numbers[1]];
        let mut line = words.into_iter().map(quoted).collect::<io::Result<Vec<_>>>()?.join(&u16::from(b' '));
        line.push(0);
        let mut started: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
        let flags = CREATE_SUSPENDED | DETACHED_PROCESS | EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT;
        let (application, block, place) = (wide(program.as_os_str()), block(environment), wide(folder.as_os_str()));
        checked(unsafe {
            CreateProcessAsUserW(tokens.locked.as_raw_handle(), application.as_ptr(), line.as_mut_ptr(), null(), null(), 1, flags, block.as_ptr().cast::<c_void>(), place.as_ptr(), &info.StartupInfo, &mut started)
        })?;
        let (process, thread) = (owned(started.hProcess), owned(started.hThread));
        let process = Process { job, program: process };
        let raw = thread.as_raw_handle();
        checked(unsafe { SetThreadToken(&raw, tokens.loading.as_raw_handle()) })?;
        checked(i32::from(unsafe { ResumeThread(raw) } != u32::MAX))?;
        Ok((process, Pipes { to: File::from(to), from: File::from(from) }))
    }

    impl Process {
        pub fn stop(&self) {
            unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) };
        }

        pub fn kill(&self) {
            self.stop();
            unsafe { WaitForSingleObject(self.program.as_raw_handle(), LONGEST_END) };
        }

        pub fn over(&self, _memory: u64) -> bool {
            false
        }

        pub fn hit_memory(&self, memory: u64) -> bool {
            let mut used: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
            let asked = unsafe { QueryInformationJobObject(self.job.as_raw_handle(), JobObjectExtendedLimitInformation, (&raw mut used).cast(), std::mem::size_of_val(&used) as u32, null_mut()) };
            asked != 0 && used.PeakJobMemoryUsed as u64 >= memory / 10 * 9
        }
    }

    pub fn pipes_of_worker(words: &[String]) -> io::Result<(File, File)> {
        let [from, to] = words else { return Err(io::ErrorKind::InvalidInput.into()) };
        let handle = |word: &String| word.parse::<usize>().map_err(|_| io::Error::from(io::ErrorKind::InvalidInput));
        let (from, to) = (handle(from)?, handle(to)?);
        Ok(unsafe { (File::from_raw_handle(from as HANDLE), File::from_raw_handle(to as HANDLE)) })
    }
}
