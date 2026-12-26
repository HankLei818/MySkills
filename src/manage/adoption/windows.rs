//! Compare the owner security identifier to the process user. Query the file
//! identity and hard-link count through the same handle, without following a
//! reparse point. The standard library does not expose these on stable Windows.
use anyhow::{Result, ensure};
use std::{
    ffi::c_void,
    fs,
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    ptr::null_mut,
};
type Handle = *mut c_void;

// BY_HANDLE_FILE_INFORMATION uses 32-bit DWORDs for both halves of FILETIME.
#[derive(Default)]
#[repr(C)]
struct FileInfo {
    attributes: u32,
    created: [u32; 2],
    accessed: [u32; 2],
    written: [u32; 2],
    volume: u32,
    size: [u32; 2],
    links: u32,
    high: u32,
    low: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> Handle;
    fn GetFileInformationByHandle(file: Handle, info: *mut FileInfo) -> i32;
    fn LocalFree(memory: Handle) -> Handle;
}
#[link(name = "advapi32")]
unsafe extern "system" {
    fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
    fn GetTokenInformation(
        token: Handle,
        class: i32,
        buffer: Handle,
        size: u32,
        written: *mut u32,
    ) -> i32;
    fn GetSecurityInfo(
        file: Handle,
        kind: i32,
        flags: u32,
        owner: *mut Handle,
        group: *mut Handle,
        dacl: *mut Handle,
        sacl: *mut Handle,
        descriptor: *mut Handle,
    ) -> u32;
    fn EqualSid(first: Handle, second: Handle) -> i32;
}

pub(crate) fn owned(path: &Path, meta: &fs::Metadata) -> Result<[u64; 2]> {
    let file = fs::OpenOptions::new()
        .access_mode(0x20000 | 0x80) // READ_CONTROL | FILE_READ_ATTRIBUTES
        .custom_flags(0x02000000 | 0x00200000) // BACKUP_SEMANTICS | OPEN_REPARSE_POINT
        .open(path)?;
    let mut info = FileInfo::default();
    // SAFETY: all output pointers address initialized storage. The token is
    // owned until the end of this block. The TOKEN_USER buffer is pointer
    // aligned and lives through EqualSid, as does the security descriptor.
    unsafe {
        ensure!(
            GetFileInformationByHandle(file.as_raw_handle(), &mut info) != 0
                && info.attributes & 0x400 == 0,
            "文件身份无法核验或含目录联接"
        );
        ensure!(
            meta.is_dir() || info.links == 1,
            "存在硬链接，请先核对其他引用"
        );
        let mut token = null_mut();
        ensure!(
            OpenProcessToken(GetCurrentProcess(), 8, &mut token) != 0,
            "无法读取本机用户身份"
        );
        let token = OwnedHandle::from_raw_handle(token);
        let mut size = 0;
        GetTokenInformation(token.as_raw_handle(), 1, null_mut(), 0, &mut size);
        ensure!(
            (size_of::<usize>() as u32..=4096).contains(&size),
            "用户标识无效"
        );
        let mut user = vec![0usize; (size as usize).div_ceil(size_of::<usize>())];
        ensure!(
            GetTokenInformation(
                token.as_raw_handle(),
                1,
                user.as_mut_ptr().cast(),
                size,
                &mut size
            ) != 0
                && user[0] != 0,
            "无法确认当前用户"
        );
        let (mut owner, mut descriptor) = (null_mut(), null_mut());
        // SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION. The owner SID is a
        // pointer into the descriptor, which must be released with LocalFree.
        ensure!(
            GetSecurityInfo(
                file.as_raw_handle(),
                1,
                1,
                &mut owner,
                null_mut(),
                null_mut(),
                null_mut(),
                &mut descriptor
            ) == 0,
            "无法核验目录归属"
        );
        let matches = !owner.is_null() && EqualSid(owner, user[0] as Handle) != 0;
        LocalFree(descriptor);
        ensure!(matches, "目录或文件不属于当前用户");
    }
    Ok([
        u64::from(info.volume),
        (u64::from(info.high) << 32) | u64::from(info.low),
    ])
}
