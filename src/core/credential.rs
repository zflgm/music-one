//! Navidrome 密码的安全存储。
//!
//! 设计目标：不引入额外 crate、不写入配置文件/日志、不依赖 Windows 凭据管理器里
//! 容易受目标名称/策略影响的条目，直接把密文保存在 `%APPDATA%\MusicOne\credential.dat`。
//! 加密使用 Windows DPAPI（`CryptProtectData`/`CryptUnprotectData`），绑定当前
//! Windows 登录用户；换电脑或换 Windows 账号后无法解密，此时提示用户重新输入密码即可。

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

pub struct CredentialStore {
    path: PathBuf,
}

impl CredentialStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// 默认位置：`%APPDATA%\MusicOne\credential.dat`。
    pub fn default_store() -> Self {
        Self::new(crate::core::config::credential_path())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    #[allow(dead_code)]
    pub fn has_password(&self) -> bool {
        fs::metadata(&self.path)
            .map(|meta| meta.len() > 0)
            .unwrap_or(false)
    }

    /// 用 DPAPI 加密并保存密码。空密码不保存。
    pub fn save_password(&self, password: &str) -> Result<()> {
        if password.is_empty() {
            anyhow::bail!("密码为空，无法保存");
        }
        let cipher = platform::protect(password.as_bytes())?;
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("创建凭据目录失败：{}", parent.display()))?;
        }
        let tmp = self.path.with_extension("dat.tmp");
        fs::write(&tmp, &cipher)
            .with_context(|| format!("写入凭据临时文件失败：{}", tmp.display()))?;
        if let Err(error) = fs::rename(&tmp, &self.path) {
            let _ = fs::remove_file(&tmp);
            return Err(error).with_context(|| {
                format!("保存凭据文件失败：{}", self.path.display())
            });
        }
        Ok(())
    }

    /// 读取并解密密码。文件不存在视为“尚未保存”；文件损坏/无法解密时返回错误。
    pub fn load_password(&self) -> Result<Option<String>> {
        let cipher = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(error).with_context(|| {
                    format!("读取凭据文件失败：{}", self.path.display())
                });
            }
        };
        if cipher.is_empty() {
            return Ok(None);
        }
        let plain = platform::unprotect(&cipher)
            .context("无法解密已保存的密码（可能更换了 Windows 账号或凭据文件损坏），请重新输入密码")?;
        let password = String::from_utf8(plain).context("已保存的密码不是有效的 UTF-8 文本")?;
        if password.is_empty() {
            return Ok(None);
        }
        Ok(Some(password))
    }

    #[allow(dead_code)]
    pub fn clear_password(&self) -> Result<()> {
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error).with_context(|| {
                format!("删除凭据文件失败：{}", self.path.display())
            }),
        }
    }
}

#[cfg(windows)]
mod platform {
    use std::ffi::c_void;
    use std::ptr;

    use anyhow::{Result, bail};

    /// `CRYPTPROTECT_UI_FORBIDDEN`：禁止任何系统弹窗，失败直接返回错误。
    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;

    #[repr(C)]
    struct DataBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }

    #[link(name = "crypt32")]
    unsafe extern "system" {
        fn CryptProtectData(
            p_data_in: *const DataBlob,
            sz_data_descr: *const u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *mut c_void,
            p_prompt_struct: *mut c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;

        fn CryptUnprotectData(
            p_data_in: *const DataBlob,
            ppsz_data_descr: *mut *mut u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *mut c_void,
            p_prompt_struct: *mut c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LocalFree(h_mem: *mut c_void) -> *mut c_void;
    }

    fn byte_len(len: usize) -> Result<u32> {
        u32::try_from(len).map_err(|_| anyhow::anyhow!("数据过长，无法进行 Windows 凭据加密"))
    }

    /// 把 DPAPI 输出缓冲区复制为 Vec，并无论是否成功都释放系统内存。
    unsafe fn take_output_blob(output: &mut DataBlob) -> Vec<u8> {
        let bytes = if output.pb_data.is_null() || output.cb_data == 0 {
            Vec::new()
        } else {
            unsafe { std::slice::from_raw_parts(output.pb_data, output.cb_data as usize).to_vec() }
        };
        if !output.pb_data.is_null() {
            unsafe {
                LocalFree(output.pb_data as *mut c_void);
            }
        }
        output.pb_data = ptr::null_mut();
        output.cb_data = 0;
        bytes
    }

    pub fn protect(plain: &[u8]) -> Result<Vec<u8>> {
        if plain.is_empty() {
            return Ok(Vec::new());
        }
        let input = DataBlob {
            cb_data: byte_len(plain.len())?,
            pb_data: plain.as_ptr() as *mut u8,
        };
        let mut output = DataBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };
        let ok = unsafe {
            CryptProtectData(
                &input,
                ptr::null(),
                ptr::null(),
                ptr::null_mut(),
                ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            let error = std::io::Error::last_os_error();
            let _ = unsafe { take_output_blob(&mut output) };
            bail!("Windows DPAPI 加密失败：{error}");
        }
        let bytes = unsafe { take_output_blob(&mut output) };
        if bytes.is_empty() {
            bail!("Windows DPAPI 返回了空密文");
        }
        Ok(bytes)
    }

    pub fn unprotect(cipher: &[u8]) -> Result<Vec<u8>> {
        if cipher.is_empty() {
            return Ok(Vec::new());
        }
        let input = DataBlob {
            cb_data: byte_len(cipher.len())?,
            pb_data: cipher.as_ptr() as *mut u8,
        };
        let mut output = DataBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };
        let ok = unsafe {
            CryptUnprotectData(
                &input,
                ptr::null_mut(),
                ptr::null(),
                ptr::null_mut(),
                ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            let error = std::io::Error::last_os_error();
            let _ = unsafe { take_output_blob(&mut output) };
            bail!("Windows DPAPI 解密失败：{error}");
        }
        Ok(unsafe { take_output_blob(&mut output) })
    }
}

#[cfg(not(windows))]
mod platform {
    use anyhow::{Result, bail};

    pub fn protect(_plain: &[u8]) -> Result<Vec<u8>> {
        bail!("当前系统不支持 Windows DPAPI 凭据加密");
    }

    pub fn unprotect(_cipher: &[u8]) -> Result<Vec<u8>> {
        bail!("当前系统不支持 Windows DPAPI 凭据加密");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_store_path(name: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("music-one-cred-{name}-{stamp}.dat"))
    }

    #[test]
    fn dpapi_roundtrip_hides_plaintext() {
        if !cfg!(windows) {
            return;
        }
        let secret = "p@ssw0rd-测试-123";
        let cipher = platform::protect(secret.as_bytes()).unwrap();
        assert!(!cipher.is_empty());
        assert_ne!(cipher, secret.as_bytes());
        assert!(!cipher.windows(secret.len()).any(|w| w == secret.as_bytes()));
        let plain = platform::unprotect(&cipher).unwrap();
        assert_eq!(String::from_utf8(plain).unwrap(), secret);
    }

    #[test]
    fn store_save_load_clear_roundtrip() {
        if !cfg!(windows) {
            return;
        }
        let path = temp_store_path("roundtrip");
        let store = CredentialStore::new(&path);
        assert!(!store.has_password());
        assert_eq!(store.load_password().unwrap(), None);
        store.save_password("hello-密码").unwrap();
        assert!(store.has_password());
        assert_eq!(
            store.load_password().unwrap().as_deref(),
            Some("hello-密码")
        );
        store.clear_password().unwrap();
        assert!(!store.has_password());
        assert_eq!(store.load_password().unwrap(), None);
        let _ = fs::remove_file(&path);
    }
}
