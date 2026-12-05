//! Offscreen fixtures and explicit asusd probes; no second shell daemon needed.
//! cargo run --release --example rog -- --dump | --live | --brightness-test | --shots
use aylur_shell::{
    services::rog,
    ui::{self, scale::Scale, Screen},
    views::{self, BarPos, State},
};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

fn fixture() -> Value {
    let mut attrs = serde_json::Map::new();
    for (name, value, min, max) in [
        ("nv_dynamic_boost", 15, 0, 25),
        ("nv_temp_target", 87, 75, 87),
        ("nv_tgp", 80, 35, 100),
        ("ppt_pl1_spl", 45, 15, 80),
        ("ppt_pl2_sppt", 65, 15, 100),
        ("ppt_pl3_fppt", 80, 15, 120),
    ] {
        attrs.insert(
            name.into(),
            json!({"value":value,"min":min,"max":max,"step":1,"possible":[],"writable":true}),
        );
    }
    attrs.insert(
        "panel_overdrive".into(),
        json!({"value":1,"possible":[0,1],"writable":true}),
    );
    attrs.insert("gpu_mux_mode".into(), json!({"value":0,"writable":false}));
    attrs.insert("dgpu_disable".into(), json!({"value":0,"writable":false}));
    let fans=["CPU","GPU","MID"].into_iter().map(|name| {
        let mut f=json!({"name":name,"temp":[30,40,50,60,70,80,90,100],"pwm":[0,30,45,75,110,150,200,255],"enabled":true});
        f["chart_path"]=json!(rog::chart_path(&f));f
    }).collect::<Vec<_>>();
    json!({"available":true,"model":"ROG Zephyrus G16 GA605KP","profile":0,"profile_name":rog::profile_name(0),
        "profiles":([2,0,1].map(|id|json!({"id":id,"name":rog::profile_name(id)}))),"on_ac":0,"on_battery":2,"auto_ac":true,"auto_battery":true,
        "charge_limit":80,"ppt_enabled":true,"attrs":attrs,"keyboard":{"brightness":2,"levels":[0,1,2,3],"static_colour":true,"colour":[166,0,0]},"fans":fans,"error":null})
}
fn main() -> Result<(), String> {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/rog");
    std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let live = std::env::args().nth(1).as_deref() == Some("--live");
    match std::env::args().nth(1).as_deref() {
        Some("--dump") => {
            println!(
                "{}",
                serde_json::to_string_pretty(&rog::read_topic()).unwrap()
            );
            return Ok(());
        }
        Some("--brightness-test") => {
            let before = rog::read_topic();
            if before["keyboard"]["brightness"] != 2 {
                return Err("Se esperaba brillo medio (2); prueba cancelada sin escribir".into());
            }
            let low = rog::command(&["brightness", "1"]);
            let actual = rog::read_topic()["keyboard"]["brightness"].clone();
            // Always restore, including a failed readback or a failed first call.
            let restore = rog::command(&["brightness", "2"]);
            let after = rog::read_topic()["keyboard"]["brightness"].clone();
            restore?;
            low?;
            if actual != 1 || after != 2 {
                return Err(format!(
                    "Lectura inesperada: bajo={actual}, restaurado={after}"
                ));
            }
            println!("Brillo verificado y restaurado: 2 → 1 → 2");
            return Ok(());
        }
        Some("--watch") => {
            rog::start();
            loop {
                std::thread::park();
            }
        }
        _ => {}
    }
    std::env::set_var("XDG_CACHE_HOME", root.join("cache"));
    let mut st = State {
        pos: BarPos::Left,
        screen: Screen {
            width: 1600,
            height: 1000,
        },
        topics: HashMap::new(),
        open: HashSet::new(),
        launcher_query: String::new(),
        clipboard_query: String::new(),
        ui: HashMap::new(),
    };
    let data = if live {
        // Read-only live probe: snapshot includes FanCurveData for the current
        // profile. Never call a hardware-writing command in this mode.
        let data = rog::read_topic();
        if data["available"] != true || data["fans"].as_array().is_none_or(|f| f.is_empty()) {
            return Err("asusd o FanCurveData no disponible".into());
        }
        std::fs::write(
            root.join("live-topic.json"),
            serde_json::to_string_pretty(&data).unwrap(),
        )
        .map_err(|e| e.to_string())?;
        data
    } else {
        fixture()
    };
    st.topics.insert("rog", data);
    if !live {
        st.topics.insert(
            "sys",
            json!({"battery":{"percent":80,"on_ac":true,"status":"Not charging"}}),
        );
    }
    if live {
        check_bounds(&st)?;
        ui::render_to_png_scaled(
            views::rog::panel(&st, st.screen),
            1600,
            1000,
            Scale::new(1.6),
            None,
            &root.join("rog-live-1.6x.png"),
        )?;
        println!(
            "Lectura FanCurveData verificada; PNG: {}",
            root.join("rog-live-1.6x.png").display()
        );
        return Ok(());
    }
    let shots = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/shots");
    std::fs::create_dir_all(&shots).map_err(|e| e.to_string())?;
    for theme in [
        aylur_shell::theme::Theme::Dark,
        aylur_shell::theme::Theme::Light,
    ] {
        aylur_shell::theme::set(theme);
        for ppt in [false, true] {
            st.topics.get_mut("rog").unwrap()["ppt_enabled"] = json!(ppt);
            check_bounds(&st)?;
            let name = format!(
                "rog-bento-{}-ppt-{}.png",
                theme.as_str(),
                if ppt { "on" } else { "off" }
            );
            ui::render_to_png(
                &views::rog::panel(&st, st.screen),
                1600,
                1000,
                &shots.join(name),
            )?;
        }
    }
    // Also exercise the expanded editor at the live display scale.
    st.ui.insert("rog_cpu_editor", 1);
    check_bounds(&st)?;
    ui::render_to_png_scaled(
        views::rog::panel(&st, st.screen),
        1600,
        1000,
        Scale::new(1.6),
        None,
        &shots.join("rog-bento-light-editor-1.6x.png"),
    )?;
    println!("PNG: {}", shots.display());
    Ok(())
}

/// Check logical layout, including a shorter monitor that must
/// scroll. The viewport must stay inside the panel's padded border box.
fn check_bounds(st: &State) -> Result<(), String> {
    for height in [1000, 650] {
        let screen = Screen {
            width: 1600,
            height,
        };
        let panel = views::rog::panel(st, screen);
        let w = screen.width as f32;
        let h = screen.height as f32;
        let p = ui::locate(&panel, w, h, "rog_panel").ok_or("Panel sin geometría")?;
        let v = ui::locate(&panel, w, h, "rog_viewport").ok_or("Viewport sin geometría")?;
        let pad = 24.0;
        if p.1 < 12.0 - 1.0
            || p.1 + p.3 > h - 12.0 + 1.0
            || v.1 + v.3 > p.1 + p.3 - pad + 1.0
            || v.0 < p.0 + pad - 1.0
            || v.0 + v.2 > p.0 + p.2 - pad + 1.0
        {
            return Err(format!(
                "Contenido fuera del panel: monitor={w}×{h}, panel={p:?}, viewport={v:?}"
            ));
        }
        println!("Geometría lógica: monitor={w}×{h}, panel={p:?}, viewport={v:?}");
    }
    Ok(())
}
