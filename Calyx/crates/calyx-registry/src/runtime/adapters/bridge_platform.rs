use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use calyx_core::{CalyxError, Result};

#[cfg(not(windows))]
pub(super) fn assign_child_to_cleanup_job(_child: &mut std::process::Child) -> Result<()> {
    Ok(())
}

#[cfg(windows)]
pub(super) fn assign_child_to_cleanup_job(child: &mut std::process::Child) -> Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;

    let job = helper_cleanup_job()?;
    let process = child.as_raw_handle() as windows_sys::Win32::Foundation::HANDLE;
    let ok = unsafe { AssignProcessToJobObject(job, process) };
    if ok == 0 {
        return Err(CalyxError::lens_unreachable(format!(
            "assign multimodal adapter child to Windows cleanup job failed: {}",
            std::io::Error::last_os_error()
        )));
    }
    Ok(())
}

#[cfg(windows)]
fn helper_cleanup_job() -> Result<windows_sys::Win32::Foundation::HANDLE> {
    use std::sync::OnceLock;

    static JOB: OnceLock<std::result::Result<CleanupJob, String>> = OnceLock::new();
    match JOB.get_or_init(create_cleanup_job) {
        Ok(job) => Ok(job.0),
        Err(error) => Err(CalyxError::lens_unreachable(error.clone())),
    }
}

#[cfg(windows)]
struct CleanupJob(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
unsafe impl Send for CleanupJob {}

#[cfg(windows)]
unsafe impl Sync for CleanupJob {}

#[cfg(windows)]
impl Drop for CleanupJob {
    fn drop(&mut self) {
        unsafe {
            let _ = windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

#[cfg(windows)]
fn create_cleanup_job() -> std::result::Result<CleanupJob, String> {
    use std::mem;
    use std::ptr;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::JobObjects::{
        CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
    };

    unsafe {
        let job = CreateJobObjectW(ptr::null(), ptr::null());
        if job.is_null() {
            return Err(format!(
                "create Windows cleanup job for multimodal adapters failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if ok == 0 {
            let error = std::io::Error::last_os_error();
            let _ = CloseHandle(job);
            return Err(format!(
                "configure Windows cleanup job for multimodal adapters failed: {error}"
            ));
        }
        Ok(CleanupJob(job))
    }
}

pub(super) fn cuda_ld_library_path(command: &str) -> Option<OsString> {
    let mut dirs = nvidia_library_dirs(command);
    if dirs.is_empty() {
        return env::var_os("LD_LIBRARY_PATH");
    }
    if let Some(existing) = env::var_os("LD_LIBRARY_PATH") {
        dirs.extend(env::split_paths(&existing));
    }
    env::join_paths(dirs).ok()
}

fn nvidia_library_dirs(command: &str) -> Vec<PathBuf> {
    let python = Path::new(command);
    let Some(venv_root) = python.parent().and_then(Path::parent) else {
        return Vec::new();
    };
    let lib_root = venv_root.join("lib");
    let Ok(python_dirs) = std::fs::read_dir(lib_root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for python_dir in python_dirs.flatten() {
        let site = python_dir.path().join("site-packages").join("nvidia");
        collect_nvidia_lib_dirs(&site, &mut out);
    }
    out
}

#[cfg(windows)]
pub(super) fn gpu_dll_path(command: &str) -> Option<OsString> {
    let mut dirs = windows_gpu_dll_dirs(command);
    if let Some(cuda_path) = env::var_os("CUDA_PATH") {
        let cuda_bin = PathBuf::from(cuda_path).join("bin");
        if cuda_bin.is_dir() {
            dirs.push(cuda_bin);
        }
    }
    if dirs.is_empty() {
        return env::var_os("PATH");
    }
    if let Some(existing) = env::var_os("PATH") {
        dirs.extend(env::split_paths(&existing));
    }
    env::join_paths(dirs).ok()
}

#[cfg(windows)]
fn windows_gpu_dll_dirs(command: &str) -> Vec<PathBuf> {
    let python = Path::new(command);
    let Some(venv_root) = python.parent().and_then(Path::parent) else {
        return Vec::new();
    };
    let site = venv_root.join("Lib").join("site-packages");
    let mut out = Vec::new();
    for candidate in [
        site.join("tensorrt_libs"),
        site.join("onnxruntime").join("capi"),
        site.join("nvidia").join("cu13").join("bin").join("x86_64"),
        site.join("nvidia").join("cudnn").join("bin"),
    ] {
        if candidate.is_dir() {
            out.push(candidate);
        }
    }
    out
}

fn collect_nvidia_lib_dirs(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(packages) = std::fs::read_dir(root) else {
        return;
    };
    for package in packages.flatten() {
        let candidate = package.path().join("lib");
        if candidate.is_dir() {
            out.push(candidate);
        }
    }
}
