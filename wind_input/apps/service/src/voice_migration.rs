//! Fcitx5 的旧选项曾覆盖清风设置。仅在本机首次升级时继承有效选项。
use std::path::PathBuf;
use wind_config::Config;

pub(super) fn migrate() -> anyhow::Result<()> {
    if wind_config::variant::is_portable() || wind_config::variant::is_dev() {
        return Ok(());
    }
    let Some(state) = Config::state_dir() else {
        return Ok(());
    };
    let marker = state.join("fcitx-voice-migrated");
    if marker.try_exists()? {
        return Ok(());
    }
    let dir = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let Some(root) = dir("FCITX_CONFIG_HOME").or_else(|| {
        dir("XDG_CONFIG_HOME")
            .or_else(|| dir("HOME").map(|p| p.join(".config")))
            .map(|p| p.join("fcitx5"))
    }) else {
        return Ok(());
    };
    let file = root.join("conf/windinput.conf");
    if file.try_exists()? {
        let old = std::fs::read_to_string(file)?;
        let (mode, session, hold) = legacy(&old);
        let cfg = Config::load(Config::data_dir().as_deref())?;
        if let Some(mode) = mode
            && cfg.keys.voice_mode != mode
        {
            Config::set_user_string(&["keys", "voice_mode"], mode)?;
        }
        if let Some(session) = session
            && cfg.keys.voice_native_session != session
        {
            Config::set_user_string(&["keys", "voice_native_session"], session)?;
        }
        if let Some(hold) = hold
            && cfg.keys.voice_community_alt != hold
        {
            Config::set_user_bool(&["keys", "voice_community_alt"], hold)?;
        }
    }
    std::fs::create_dir_all(state)?;
    std::fs::write(marker, [])?;
    Ok(())
}

fn legacy(ini: &str) -> (Option<&str>, Option<&str>, Option<bool>) {
    let mut mode = None;
    let mut native = None;
    let mut session = None;
    let mut hold = None;
    for line in ini
        .lines()
        .map(str::trim)
        .take_while(|s| !s.starts_with('['))
    {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "VoiceMode" => mode = Some(value),
            "NativeVoice" => native = Some(value),
            "VoiceSessionFile" if std::path::Path::new(value).is_absolute() => {
                session = Some(value)
            }
            "NativeHold" if matches!(value, "True" | "False") => hold = Some(value == "True"),
            _ => {}
        }
    }
    let backend = match (mode, native) {
        (Some("原生模式" | "社区豆包桥接"), _) | (None, Some("True")) => {
            Some("community")
        }
        (Some("清风原生模式"), _) => Some("native"),
        (Some("桥接模式"), _) | (None, Some("False")) => Some("bridge"),
        _ => None,
    };
    (backend, session, hold)
}

#[cfg(test)]
#[path = "voice_migration_tests.rs"]
mod tests;
