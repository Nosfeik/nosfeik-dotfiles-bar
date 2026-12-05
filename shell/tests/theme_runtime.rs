//! Isolated integration-test process: no X server, services or real user cache.
use aylur_shell::{
    theme::{self, Theme},
    ui::{App, Effect},
    views::{Msg, ShellApp},
};

#[test]
fn commands_toggle_persist_restore_and_repaint() {
    let cache = std::env::temp_dir().join(format!("aylur-theme-test-{}", std::process::id()));
    std::fs::create_dir_all(&cache).unwrap();
    std::env::set_var("XDG_CACHE_HOME", &cache);
    let saved = cache.join("bar-daemon/theme");
    theme::restore();
    assert_eq!(theme::current(), Theme::Dark);
    let mut app = ShellApp::new();
    for (command, expected) in [
        ("light", Theme::Light),
        ("dark", Theme::Dark),
        ("toggle", Theme::Light),
    ] {
        let (result, effects) = app.on_command(&["theme".into(), command.into()]);
        result.unwrap();
        assert!(matches!(effects.as_slice(), [Effect::Repaint]));
        assert_eq!(theme::current(), expected);
        assert_eq!(
            std::fs::read_to_string(&saved).unwrap().trim(),
            expected.as_str()
        );
        theme::set(expected.toggled());
        theme::restore();
        assert_eq!(theme::current(), expected);
    }
    let fx = app.update(Msg::ThemeToggle);
    assert!(matches!(fx.as_slice(), [Effect::Repaint]));
    assert_eq!(theme::current(), Theme::Dark);
    for args in [
        vec!["theme"],
        vec!["theme", "sepia"],
        vec!["theme", "light", "extra"],
    ] {
        let args: Vec<String> = args.iter().map(|s| (*s).into()).collect();
        let (result, effects) = app.on_command(&args);
        assert!(result.unwrap_err().contains("usage: theme"));
        assert!(effects.is_empty());
        assert_eq!(theme::current(), Theme::Dark);
    }
    std::fs::write(&saved, "corrupt\n").unwrap();
    theme::restore();
    assert_eq!(theme::current(), Theme::Dark);
    // A failed persistence write leaves the live palette unchanged.
    let bad_cache = cache.join("file");
    std::fs::write(&bad_cache, "not a directory").unwrap();
    std::env::set_var("XDG_CACHE_HOME", bad_cache);
    let (result, effects) = app.on_command(&["theme".into(), "light".into()]);
    assert!(result.is_err());
    assert!(effects.is_empty());
    assert_eq!(theme::current(), Theme::Dark);
    std::fs::remove_dir_all(cache).unwrap();
}
