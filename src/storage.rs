use crate::{config::Document, platform};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    ptr::null,
};
use windows_sys::Win32::Storage::FileSystem::ReplaceFileW;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WindowPrefs {
    // Only the current user's Run key can enable login startup.
    #[serde(skip)]
    pub startup: bool,
    pub run_as_admin: bool,
    pub close_to_tray: bool,
    pub notifications: bool,
    pub confirm_actions: bool,
}

impl Default for WindowPrefs {
    fn default() -> Self {
        Self {
            startup: false,
            run_as_admin: true,
            close_to_tray: true,
            notifications: true,
            confirm_actions: true,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub nginx_path: String,
    pub config_path: String,
    pub theme: String,
    pub log_retention_days: u32,
    pub auto_reload_after_save: bool,
    pub window: WindowPrefs,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            nginx_path: String::new(),
            config_path: String::new(),
            theme: "auto".into(),
            log_retention_days: 30,
            auto_reload_after_save: true,
            window: WindowPrefs::default(),
        }
    }
}

pub fn data(name: &str) -> Result<PathBuf> {
    let dir = PathBuf::from(env::var_os("LOCALAPPDATA").context("无法获取 LOCALAPPDATA")?)
        .join("nginx-tool");
    fs::create_dir_all(&dir)?;
    Ok(dir.join(name))
}

pub fn read_json<T: DeserializeOwned + Default>(file: &Path) -> Result<T> {
    match fs::read(file) {
        Ok(buf) => {
            serde_json::from_slice(&buf).with_context(|| format!("无法解析 {}", file.display()))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e.into()),
    }
}

pub fn json(file: &Path, value: &impl Serialize) -> Result<()> {
    let temp = Temp::write(file, &serde_json::to_vec(value)?)?;
    fs::rename(&temp.0, file)?;
    Ok(())
}

impl Settings {
    pub fn load() -> Result<Self> {
        let path = data("settings.json")?;
        let old = env::var_os("APPDATA")
            .map(|p| PathBuf::from(p).join("nginx-config-manager/settings.json"));
        let mut settings: Self = match old {
            Some(old) if !path.try_exists()? && old.is_file() => read_json(&old)?,
            _ => read_json(&path)?,
        };
        settings.log_retention_days = settings.log_retention_days.clamp(1, 365);
        settings.window.startup = platform::startup_value()?.is_some();
        Ok(settings)
    }

    pub fn save(&self) -> Result<()> {
        ensure!(
            (1..=365).contains(&self.log_retention_days),
            "日志保留天数应为 1 至 365"
        );
        let path = data("settings.json")?;
        let prev = platform::startup_value()?;
        let next = self
            .window
            .startup
            .then(platform::startup_command)
            .transpose()?;
        if prev != next {
            platform::set_startup(next.as_deref()).context("更新登录启动项失败")?;
        }
        if let Err(e) = json(&path, self) {
            if prev != next {
                platform::set_startup(prev.as_deref()).context("设置写入失败，启动项还原失败")?;
            }
            return Err(e);
        }
        Ok(())
    }

    pub fn exe(&self) -> Result<PathBuf> {
        let mut path = PathBuf::from(&self.nginx_path);
        if path.is_dir() {
            path.push("nginx.exe");
        }
        ensure!(
            path.is_absolute()
                && path.is_file()
                && path
                    .file_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case("nginx.exe")),
            "请在设置中选择 nginx.exe 或其所在目录"
        );
        Ok(path)
    }

    pub fn config(&self) -> Result<PathBuf> {
        let path = PathBuf::from(&self.config_path);
        ensure!(
            path.is_absolute() && path.is_file(),
            "请在设置中选择有效的配置文件"
        );
        Ok(path)
    }
}

struct Temp(PathBuf);
impl Temp {
    fn write(file: &Path, bytes: &[u8]) -> Result<Self> {
        let suffix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let path = file.with_file_name(format!(".nginx-tool-{}-{suffix}.tmp", std::process::id()));
        let mut out = fs::File::create_new(&path).context("无法在同目录创建临时文件")?;
        let temp = Self(path);
        out.write_all(bytes)?;
        out.sync_all()?;
        Ok(temp)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub fn load_config(file: &Path) -> Result<Document> {
    ensure!(
        file.metadata()?.len() <= 8 * 1024 * 1024,
        "主配置超过 8 MiB，请在外部编辑"
    );
    Document::parse(fs::read_to_string(file).context("请检查配置路径及 UTF-8 编码")?)
}

pub fn replace(
    file: &Path,
    before: &str,
    after: &str,
    validate: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    ensure!(
        !file.symlink_metadata()?.is_symlink(),
        "请直接选择链接指向的配置文件"
    );
    ensure!(after.len() <= 8 * 1024 * 1024, "配置超过 8 MiB");
    let unchanged = || -> Result<()> {
        ensure!(
            fs::read(file)? == before.as_bytes(),
            "文件已被外部修改，请重新读取后再编辑"
        );
        Ok(())
    };
    unchanged()?;
    let temp = Temp::write(file, after.as_bytes())?;
    validate(&temp.0)?;
    unchanged()?;
    let backup = platform::wide(&format!("{}.nginx-tool.bak", file.display()));
    let target = platform::wide(&file.to_string_lossy());
    let source = platform::wide(&temp.0.to_string_lossy());
    // Keep the target ACL and the last good file. Never truncate the live configuration.
    if unsafe {
        ReplaceFileW(
            target.as_ptr(),
            source.as_ptr(),
            backup.as_ptr(),
            0,
            null(),
            null(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error())
            .context("替换配置失败，请检查权限和同目录 .nginx-tool.bak");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_preferences_never_enable_login_by_deserialization() -> Result<()> {
        let settings: Settings =
            serde_json::from_str(r#"{"nginxPath":"C:\\nginx","theme":"dark","startup":true}"#)?;
        assert_eq!(settings.nginx_path, r"C:\nginx");
        assert_eq!(settings.theme, "dark");
        assert_eq!(settings.log_retention_days, 30);
        assert!(settings.auto_reload_after_save);
        assert_eq!(settings.window, WindowPrefs::default());
        for silent in [true, false] {
            let mut prefs: WindowPrefs = serde_json::from_value(serde_json::json!({
                "silent": silent, "closeToTray": false, "startup": true
            }))?;
            assert!(prefs.run_as_admin && !prefs.startup && !prefs.close_to_tray);
            assert!(prefs.notifications && prefs.confirm_actions);
            prefs.run_as_admin = false;
            prefs.notifications = false;
            prefs.confirm_actions = false;
            prefs.startup = true;
            let json = serde_json::to_value(prefs)?;
            assert_eq!(
                json,
                serde_json::json!({"runAsAdmin":false, "closeToTray":false,
                    "notifications":false, "confirmActions":false})
            );
            let restored: WindowPrefs = serde_json::from_value(json)?;
            assert!(!restored.startup && !restored.run_as_admin && !restored.close_to_tray);
            assert!(!restored.notifications && !restored.confirm_actions);
        }
        Ok(())
    }
    #[test]
    fn validation_and_conflict_protect_original() -> Result<()> {
        let dir = env::temp_dir().join(format!(
            "nginx-tool-test-{}-{}",
            std::process::id(),
            crate::history::now()
        ));
        fs::create_dir(&dir)?;
        let file = dir.join("test.conf");
        fs::write(&file, "old")?;
        assert!(replace(&file, "old", "bad", |_| anyhow::bail!("bad")).is_err());
        assert_eq!(fs::read_to_string(&file)?, "old");
        assert!(
            replace(&file, "old", "new", |_| {
                fs::write(&file, "external")?;
                Ok(())
            })
            .is_err()
        );
        assert_eq!(fs::read_to_string(&file)?, "external");
        replace(&file, "external", "new", |_| Ok(()))?;
        replace(&file, "new", "next", |_| Ok(()))?;
        let backup = dir.join("test.conf.nginx-tool.bak");
        assert_eq!(fs::read_to_string(&backup)?, "new");
        fs::remove_file(backup)?;
        fs::remove_file(file)?;
        fs::remove_dir(dir)?;
        Ok(())
    }
}
