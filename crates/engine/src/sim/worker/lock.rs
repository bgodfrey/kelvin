use std::io;

#[cfg(target_os = "macos")]
pub fn apply() -> io::Result<()> {
    unsafe extern "C" {
        fn sandbox_init(profile: *const libc::c_char, flags: u64, error: *mut *mut libc::c_char) -> libc::c_int;
    }
    let mut said: *mut libc::c_char = std::ptr::null_mut();
    if unsafe { sandbox_init(c"(version 1)(deny default)".as_ptr(), 0, &mut said) } == 0 {
        return Ok(());
    }
    let why = if said.is_null() { "no reason given".into() } else { unsafe { std::ffi::CStr::from_ptr(said) }.to_string_lossy().into_owned() };
    Err(io::Error::other(why))
}

#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
pub fn apply() -> io::Result<()> {
    use libc::{BPF_ABS, BPF_JEQ, BPF_JMP, BPF_JSET, BPF_K, BPF_LD, BPF_RET, BPF_W, sock_filter};

    #[cfg(target_arch = "x86_64")]
    const ARCH: u32 = 0xc000_003e;
    #[cfg(target_arch = "aarch64")]
    const ARCH: u32 = 0xc000_00b7;
    const NUMBER: u32 = 0;
    const ARCH_AT: u32 = 4;
    const FIRST_ARGUMENT: u32 = 16;
    const ALLOWED: &[libc::c_long] = &[
        libc::SYS_read,
        libc::SYS_write,
        libc::SYS_readv,
        libc::SYS_writev,
        libc::SYS_close,
        libc::SYS_fstat,
        libc::SYS_lseek,
        libc::SYS_mmap,
        libc::SYS_munmap,
        libc::SYS_mprotect,
        libc::SYS_mremap,
        libc::SYS_madvise,
        libc::SYS_brk,
        libc::SYS_futex,
        libc::SYS_nanosleep,
        libc::SYS_clock_nanosleep,
        libc::SYS_clock_gettime,
        libc::SYS_clock_getres,
        libc::SYS_gettimeofday,
        libc::SYS_times,
        libc::SYS_getrusage,
        libc::SYS_uname,
        libc::SYS_getpid,
        libc::SYS_getppid,
        libc::SYS_gettid,
        libc::SYS_sched_yield,
        libc::SYS_sched_getaffinity,
        libc::SYS_set_robust_list,
        libc::SYS_rseq,
        libc::SYS_sigaltstack,
        libc::SYS_rt_sigaction,
        libc::SYS_rt_sigprocmask,
        libc::SYS_rt_sigreturn,
        libc::SYS_restart_syscall,
        libc::SYS_getrandom,
        libc::SYS_exit,
        libc::SYS_exit_group,
    ];
    let load = |at: u32| sock_filter { code: (BPF_LD | BPF_W | BPF_ABS) as u16, jt: 0, jf: 0, k: at };
    let end = |k: u32| sock_filter { code: (BPF_RET | BPF_K) as u16, jt: 0, jf: 0, k };
    let unless = |test: u32, k: u32, skipped: u8| sock_filter { code: (BPF_JMP | test | BPF_K) as u16, jt: 0, jf: skipped, k };
    let denied = end(libc::SECCOMP_RET_ERRNO | libc::EPERM as u32);
    let allowed = end(libc::SECCOMP_RET_ALLOW);

    let mut rules = vec![load(ARCH_AT), unless(BPF_JEQ, ARCH, 1), load(NUMBER)];
    rules.insert(2, sock_filter { code: (BPF_JMP | libc::BPF_JA) as u16, jt: 0, jf: 0, k: 1 });
    rules.insert(3, end(libc::SECCOMP_RET_KILL_PROCESS));
    for number in ALLOWED {
        rules.extend([unless(BPF_JEQ, *number as u32, 1), allowed]);
    }
    rules.extend([unless(BPF_JEQ, libc::SYS_clone3 as u32, 1), end(libc::SECCOMP_RET_ERRNO | libc::ENOSYS as u32)]);
    rules.extend([unless(BPF_JEQ, libc::SYS_clone as u32, 4), load(FIRST_ARGUMENT), unless(BPF_JSET, libc::CLONE_THREAD as u32, 1), allowed, denied]);
    let own = unsafe { libc::getpid() } as u32;
    rules.extend([unless(BPF_JEQ, libc::SYS_tgkill as u32, 4), load(FIRST_ARGUMENT), unless(BPF_JEQ, own, 1), allowed, denied]);
    rules.push(denied);

    let program = libc::sock_fprog { len: rules.len() as u16, filter: rules.as_mut_ptr() };
    if unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } != 0 {
        return Err(io::Error::last_os_error());
    }
    match unsafe { libc::syscall(libc::SYS_seccomp, libc::SECCOMP_SET_MODE_FILTER, libc::SECCOMP_FILTER_FLAG_TSYNC, &raw const program) } {
        0 => Ok(()),
        -1 => Err(io::Error::last_os_error()),
        _ => Err(io::Error::other("a thread kept its rights")),
    }
}

#[cfg(windows)]
pub fn apply() -> io::Result<()> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::Security::{CreateWellKnownSid, IsTokenRestricted, RevertToSelf, SetTokenInformation, SID_AND_ATTRIBUTES, TOKEN_ADJUST_DEFAULT, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TokenIntegrityLevel, WinUntrustedLabelSid};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    const INTEGRITY: u32 = 0x20;
    let checked = |result: i32| if result == 0 { Err(io::Error::last_os_error()) } else { Ok(()) };
    let mut own: HANDLE = std::ptr::null_mut();
    checked(unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_ADJUST_DEFAULT, &mut own) })?;
    let own = unsafe { OwnedHandle::from_raw_handle(own) };
    if unsafe { IsTokenRestricted(own.as_raw_handle()) } == 0 {
        return Err(io::Error::other("the worker was started without a restricted token"));
    }
    let mut lowest = [0u64; 9];
    let mut size = std::mem::size_of_val(&lowest) as u32;
    checked(unsafe { CreateWellKnownSid(WinUntrustedLabelSid, std::ptr::null_mut(), lowest.as_mut_ptr().cast(), &mut size) })?;
    let label = TOKEN_MANDATORY_LABEL { Label: SID_AND_ATTRIBUTES { Sid: lowest.as_mut_ptr().cast(), Attributes: INTEGRITY } };
    checked(unsafe { RevertToSelf() })?;
    checked(unsafe { SetTokenInformation(own.as_raw_handle(), TokenIntegrityLevel, (&raw const label).cast(), std::mem::size_of_val(&label) as u32) })
}

#[cfg(not(any(target_os = "macos", windows, all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))))]
pub fn apply() -> io::Result<()> {
    Err(io::Error::other("there is no lock for this kind of computer"))
}
