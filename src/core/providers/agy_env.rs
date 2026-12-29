use std::{io, os::windows::fs::MetadataExt, path::Path, process::Command};
pub fn isolate(cmd: &mut Command, home: &Path) -> io::Result<()> {
    if !home.is_absolute() {
        return Err(io::Error::other("无效的 agy 环境"));
    }
    for dir in [
        home.to_owned(),
        home.join(".gemini"),
        home.join(".gemini/antigravity-cli"),
    ] {
        std::fs::create_dir_all(&dir)?;
        if dir.symlink_metadata()?.file_attributes() & 0x400 != 0 {
            return Err(io::Error::other("拒绝使用重定向的 agy 目录"));
        }
    }
    cmd.env("USERPROFILE", home)
        .env("HOME", home)
        .env("GEMINI_HOME", home.join(".gemini"))
        .env("AGY_CLI_FORCE_FILE_TOKEN_STORAGE", "1")
        .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true");
    for k in [
        "GEMINI_API_KEY",
        "GOOGLE_API_KEY",
        "GOOGLE_APPLICATION_CREDENTIALS",
        "AGY_ADC_AUTH",
        "GOOGLE_GEMINI_BASE_URL",
        "CLOUD_CODE_URL",
        "AGY_CLI_NONINTERACTIVE_HEADLESS",
    ] {
        cmd.env_remove(k);
    }
    Ok(())
}
