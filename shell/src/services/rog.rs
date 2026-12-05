//! asusd on the system bus. Reads tolerate unavailable firmware attributes;
//! writes are allowlisted and revalidated against fresh firmware limits.
use serde_json::{json, Value};
use std::sync::Mutex;
use zbus::blocking::{Connection, MessageIterator, Proxy};
use zbus::proxy::CacheProperties;

const DEST: &str = "xyz.ljones.Asusd";
const ROOT: &str = "/xyz/ljones";
const PLATFORM: &str = "xyz.ljones.Platform";
const ARMOURY: &str = "xyz.ljones.AsusArmoury";
const AURA: &str = "xyz.ljones.Aura";
const ATTRS: &[&str] = &[
    "panel_overdrive",
    "gpu_mux_mode",
    "dgpu_disable",
    "nv_base_tgp",
    "nv_dynamic_boost",
    "nv_temp_target",
    "nv_tgp",
    "ppt_pl1_spl",
    "ppt_pl2_sppt",
    "ppt_pl3_fppt",
];
static ACCESS: Mutex<()> = Mutex::new(());
type Eight = (u8, u8, u8, u8, u8, u8, u8, u8);
type RawCurve = (String, Eight, Eight, bool);
type Led = (u32, u32, (u8, u8, u8), (u8, u8, u8), String, String);

pub fn profile_name(id: u32) -> String {
    // rog-platform/src/platform.rs PlatformProfile, also checked with asusctl profile get/list.
    match id {
        0 => "Equilibrado",
        1 => "Rendimiento",
        2 => "Silencioso",
        3 => "Bajo consumo",
        4 => "Personalizado",
        _ => return format!("Perfil {id}"),
    }
    .into()
}
/// Firmware sometimes appends the board identifier twice to product_name.
pub fn model_name(product: &str) -> String {
    let product = product.trim();
    if let Some((name, board)) = product.rsplit_once('_') {
        if name.split_whitespace().last() == Some(board) {
            return name.into();
        }
    }
    product.into()
}
fn eight(v: &[u8]) -> Eight {
    (v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7])
}
fn validated_curve(v: &Value) -> Result<RawCurve, String> {
    let read = |key: &str| -> Result<Vec<u8>, String> {
        let a = v[key]
            .as_array()
            .filter(|a| a.len() == 8)
            .ok_or("La curva requiere ocho puntos")?;
        a.iter()
            .map(|n| {
                n.as_u64()
                    .and_then(|n| u8::try_from(n).ok())
                    .ok_or_else(|| "Temperatura y PWM deben estar entre 0 y 255".into())
            })
            .collect()
    };
    let temp = read("temp")?;
    let pwm = read("pwm")?;
    if temp.windows(2).any(|w| w[0] >= w[1]) {
        return Err("Las temperaturas deben ser estrictamente crecientes".into());
    }
    Ok((
        v["name"].as_str().ok_or("Ventilador inválido")?.into(),
        eight(&pwm),
        eight(&temp),
        v["enabled"].as_bool().ok_or("Estado inválido")?,
    ))
}
fn fresh<'a>(c: &'a Connection, path: &'a str, interface: &'a str) -> zbus::Result<Proxy<'a>> {
    zbus::blocking::proxy::Builder::new(c)
        .destination(DEST)?
        .path(path)?
        .interface(interface)?
        .cache_properties(CacheProperties::No)
        .build()
}
fn prop<T>(p: &Proxy<'_>, name: &str) -> Option<T>
where
    T: TryFrom<zbus::zvariant::OwnedValue>,
    T::Error: Into<zbus::Error>,
{
    p.get_property(name).ok()
}
fn aura_path(c: &Connection) -> Option<String> {
    let p = fresh(c, "/xyz/ljones/aura", "org.freedesktop.DBus.Introspectable").ok()?;
    let xml: String = p.call("Introspect", &()).ok()?;
    xml.split("<node name=\"")
        .skip(1)
        .filter_map(|s| s.split('"').next())
        .find(|s| !s.contains('/'))
        .map(|s| format!("/xyz/ljones/aura/{s}"))
}
fn bytes(v: Eight) -> [u8; 8] {
    [v.0, v.1, v.2, v.3, v.4, v.5, v.6, v.7]
}
fn curve(raw: RawCurve) -> Value {
    let pwm = bytes(raw.1);
    let temp = bytes(raw.2);
    json!({"name":raw.0,"pwm":pwm,"temp":temp,"enabled":raw.3})
}
/// No X11 dependency: content-addressed SVG, rasterized by the engine at its actual scale.
pub fn chart_path(fan: &Value) -> Option<String> {
    let temp = fan["temp"].as_array()?;
    let pwm = fan["pwm"].as_array()?;
    if temp.len() != 8 || pwm.len() != 8 {
        return None;
    }
    let points = temp
        .iter()
        .zip(pwm)
        .map(|(t, p)| {
            format!(
                "{:.1},{:.1}",
                12.0 + (t.as_f64().unwrap_or(30.0) - 30.0).clamp(0.0, 70.0) / 70.0 * 184.0,
                62.0 - p.as_f64().unwrap_or(0.0).clamp(0.0, 255.0) / 255.0 * 54.0
            )
        })
        .collect::<Vec<_>>()
        .join(" ");
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    points.hash(&mut hash);
    let fg = crate::theme::fg();
    fg.hash(&mut hash);
    let fg = format!("#{:02x}{:02x}{:02x}", fg.r, fg.g, fg.b);
    let dir = super::util::cache_dir().join("rog");
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join(format!("{:016x}.svg", hash.finish()));
    if !path.exists() {
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="208" height="76" viewBox="0 0 208 76"><path d="M12 8V62H196 M12 35H196 M104 8V62" fill="none" stroke="{fg}" stroke-opacity=".12"/><polyline points="{points}" fill="none" stroke="{fg}" stroke-width="2" stroke-linejoin="round"/>{}</svg>"##,
            points
                .split(' ')
                .map(|p| {
                    let (x, y) = p.split_once(',').unwrap();
                    format!(r##"<circle cx="{x}" cy="{y}" r="2.5" fill="{fg}"/>"##)
                })
                .collect::<String>()
        );
        std::fs::write(&path, svg).ok()?;
    }
    Some(path.to_string_lossy().into_owned())
}
fn snapshot(c: &Connection) -> zbus::Result<Value> {
    let p = fresh(c, ROOT, PLATFORM)?;
    // Use a required property as the availability probe (no auto-starting command).
    let profile: u32 = p.get_property("PlatformProfile")?;
    let choices = prop::<Vec<u32>>(&p, "PlatformProfileChoices").unwrap_or_default();
    let ppt = prop::<bool>(&p, "EnablePptGroup").unwrap_or(false);
    let mut attrs = serde_json::Map::new();
    for name in ATTRS {
        let path = format!("{ROOT}/asus_armoury/{name}");
        if let Ok(a) = fresh(c, &path, ARMOURY) {
            let current = prop::<i32>(&a, "CurrentValue");
            let min = prop::<i32>(&a, "MinValue");
            let max = prop::<i32>(&a, "MaxValue");
            let possible = prop::<Vec<i32>>(&a, "PossibleValues").unwrap_or_default();
            attrs.insert((*name).into(),json!({"value":current,"min":min,"max":max,"possible":possible,
                "step":prop::<i32>(&a,"ScalarIncrement").filter(|n| *n>0).unwrap_or(1),
                "writable": !matches!(*name,"gpu_mux_mode"|"dgpu_disable"|"nv_base_tgp") && current.is_some(),
                "hint":if current.is_none() {"Lectura no disponible; grupo PPT desactivado o firmware sin soporte"} else {""}}));
        };
    }
    let keyboard = aura_path(c).and_then(|path| {
        let a = fresh(c,&path,AURA).ok()?;
        let led = prop::<Led>(&a,"LedModeData");
        Some(json!({"path":path,"brightness":prop::<u32>(&a,"Brightness"),
            "levels":prop::<Vec<u32>>(&a,"SupportedBrightness").unwrap_or_default(),
            "static_colour":prop::<Vec<u32>>(&a,"SupportedBasicModes").unwrap_or_default().contains(&0) && led.is_some(),
            "colour":led.map(|l| [l.2.0,l.2.1,l.2.2])}))
    });
    let fans = fresh(c, ROOT, "xyz.ljones.FanCurves")
        .ok()
        .and_then(|f| f.call::<_, _, Vec<RawCurve>>("FanCurveData", &profile).ok())
        .map(|curves| {
            curves
                .into_iter()
                .map(|r| {
                    let mut v = curve(r);
                    v["chart_path"] = json!(chart_path(&v));
                    v
                })
                .collect::<Vec<_>>()
        });
    Ok(
        json!({"available":true,"model":model_name(&std::fs::read_to_string("/sys/class/dmi/id/product_name").unwrap_or_else(|_|"ROG".into())),
        "profile":profile,"profile_name":profile_name(profile),"profiles":choices.into_iter().map(|id|json!({"id":id,"name":profile_name(id)})).collect::<Vec<_>>(),
        "on_ac":prop::<u32>(&p,"PlatformProfileOnAc"),"on_battery":prop::<u32>(&p,"PlatformProfileOnBattery"),
        "auto_ac":prop::<bool>(&p,"ChangePlatformProfileOnAc"),"auto_battery":prop::<bool>(&p,"ChangePlatformProfileOnBattery"),
        "charge_limit":prop::<u8>(&p,"ChargeControlEndThreshold"),"ppt_enabled":ppt,"keyboard":keyboard,"attrs":attrs,"fans":fans,"error":null}),
    )
}
pub fn read_topic() -> Value {
    let _guard = ACCESS.lock().unwrap_or_else(|e| e.into_inner());
    Connection::system()
        .and_then(|c| snapshot(&c))
        .unwrap_or_else(|_| json!({"available":false}))
}
pub fn refresh() {
    crate::bus::publish("rog", &read_topic());
}
// The listener owns a separate connection: register two narrow bus rules rather
// than waking for unrelated system traffic. The iterator is installed first.
fn signals(c: &Connection) -> zbus::Result<MessageIterator> {
    let messages = MessageIterator::from(c);
    let dbus = zbus::blocking::fdo::DBusProxy::new(c)?;
    dbus.add_match_rule(
        zbus::MatchRule::builder()
            .msg_type(zbus::MessageType::Signal)
            .sender(DEST)?
            .interface("org.freedesktop.DBus.Properties")?
            .member("PropertiesChanged")?
            .path_namespace(ROOT)?
            .build(),
    )?;
    dbus.add_match_rule(
        zbus::MatchRule::builder()
            .msg_type(zbus::MessageType::Signal)
            .sender("org.freedesktop.DBus")?
            .interface("org.freedesktop.DBus")?
            .member("NameOwnerChanged")?
            .add_arg(DEST)?
            .build(),
    )?;
    Ok(messages)
}
pub fn start() {
    std::thread::Builder::new()
        .name("rog".into())
        .spawn(|| {
            let Ok(c) = Connection::system() else {
                crate::bus::publish("rog", &json!({"available":false}));
                return;
            };
            // Subscribe before the first read. Include NameOwnerChanged for daemon restarts.
            let Ok(signals) = signals(&c) else {
                refresh();
                return;
            };
            refresh();
            for msg in signals.flatten() {
                let h = msg.header();
                let relevant = h.path().is_some_and(|p| p.as_str().starts_with(ROOT))
                    && h.member()
                        .is_some_and(|m| m.as_str() == "PropertiesChanged");
                let owner = h.member().is_some_and(|m| m.as_str() == "NameOwnerChanged")
                    && msg
                        .body()
                        .deserialize::<(String, String, String)>()
                        .is_ok_and(|v| v.0 == DEST);
                if relevant || owner {
                    refresh();
                }
            }
            crate::bus::publish("rog", &json!({"available":false}));
        })
        .expect("start rog service");
}
fn number(s: &str) -> Result<u32, String> {
    s.parse().map_err(|_| "Valor numérico inválido".into())
}
fn allowed_profile(p: &Proxy<'_>, s: &str) -> Result<u32, String> {
    let id = number(s)?;
    if prop::<Vec<u32>>(p, "PlatformProfileChoices")
        .unwrap_or_default()
        .contains(&id)
    {
        Ok(id)
    } else {
        Err("Perfil no disponible".into())
    }
}
fn valid_attr(name: &str, a: &Value, value: i32) -> bool {
    if !ATTRS.contains(&name)
        || matches!(name, "gpu_mux_mode" | "dgpu_disable" | "nv_base_tgp")
        || a["value"].as_i64().is_none()
    {
        return false;
    }
    let possible = a["possible"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    if !possible.is_empty() {
        return possible.iter().any(|v| v.as_i64() == Some(value as i64));
    }
    let (Some(min), Some(max)) = (a["min"].as_i64(), a["max"].as_i64()) else {
        return false;
    };
    min >= 0
        && max > min
        && (min..=max).contains(&(value as i64))
        && (value as i64 - min) % a["step"].as_i64().unwrap_or(1).max(1) == 0
}
fn write(c: &Connection, args: &[&str]) -> Result<(), String> {
    let p = fresh(c, ROOT, PLATFORM).map_err(|e| e.to_string())?;
    let result: zbus::Result<()> = match args {
        [key @ ("profile"|"on-ac"|"on-battery"),value] => {
            let id=allowed_profile(&p,value)?;
            p.set_property(match *key {"on-ac"=>"PlatformProfileOnAc","on-battery"=>"PlatformProfileOnBattery",_=>"PlatformProfile"},id).map_err(Into::into)
        }
        ["charge-limit",value] => { let n=number(value)?; if !(20..=100).contains(&n) || n%5!=0 {return Err("El límite debe ser 20–100, en pasos de 5".into());} p.set_property("ChargeControlEndThreshold",n as u8).map_err(Into::into) }
        ["full-charge"] => p.call("OneShotFullCharge",&()),
        ["brightness",value] => {
            let n=number(value)?;
            let path=aura_path(c).ok_or("Teclado no disponible")?;
            let a=fresh(c,&path,AURA).map_err(|e|e.to_string())?;
            if !prop::<Vec<u32>>(&a,"SupportedBrightness").unwrap_or_default().contains(&n) { return Err("Brillo no disponible".into()); }
            a.set_property("Brightness",n).map_err(Into::into)
        }
        ["colour",r,g,b] => {
            let rgb=(u8::try_from(number(r)?).map_err(|_|"Color inválido")?,u8::try_from(number(g)?).map_err(|_|"Color inválido")?,u8::try_from(number(b)?).map_err(|_|"Color inválido")?);
            let path=aura_path(c).ok_or("Teclado no disponible")?;
            let a=fresh(c,&path,AURA).map_err(|e|e.to_string())?;
            if !prop::<Vec<u32>>(&a,"SupportedBasicModes").unwrap_or_default().contains(&0) {return Err("Color estático no disponible".into());}
            let mut led=prop::<Led>(&a,"LedModeData").ok_or("Color no disponible")?;
            led.1=0; led.2=rgb;
            a.set_property("LedModeData",led).map_err(Into::into)
        }
        ["attr",name,value] => {
            // Validate before constructing any writable proxy, including the reboot-only attributes.
            let n=value.parse::<i32>().map_err(|_|"Valor inválido")?;
            let data=snapshot(c).map_err(|e|e.to_string())?;
            if !valid_attr(name,&data["attrs"][*name],n) {return Err("Control de solo lectura o valor fuera de rango".into());}
            let path=format!("{ROOT}/asus_armoury/{name}");
            let a=fresh(c,&path,ARMOURY).map_err(|e|e.to_string())?;
            a.set_property("CurrentValue",n).map_err(Into::into)
        }
        ["ppt", value] => {
            let enabled = match *value { "true" => true, "false" => false, _ => return Err("Valor booleano inválido".into()) };
            p.set_property("EnablePptGroup", enabled).map_err(Into::into)
        }
        [key @ ("fan-curve" | "fan-defaults"), profile, rest @ ..] => {
            let id = allowed_profile(&p, profile)?;
            if p.get_property::<u32>("PlatformProfile").map_err(|e| e.to_string())? != id {
                return Err("El perfil cambió; vuelve a editar la curva actual".into());
            }
            let f = fresh(c, ROOT, "xyz.ljones.FanCurves").map_err(|e| e.to_string())?;
            match (*key, rest) {
                ("fan-defaults", []) => f.call("SetCurvesToDefaults", &id),
                ("fan-curve", [payload]) => {
                    let v: Value = serde_json::from_str(payload).map_err(|_| "Curva inválida")?;
                    let curve = validated_curve(&v)?;
                    let current: Vec<RawCurve> = f.call("FanCurveData", &id).map_err(|e| e.to_string())?;
                    if !current.iter().any(|c| c.0 == curve.0) {
                        return Err("Ventilador no disponible para este perfil".into());
                    }
                    f.call("SetFanCurve", &(id, curve))
                }
                _ => return Err("Argumentos de curva inválidos".into()),
            }
        }
        ["fans",value] => {
            let enabled=match *value {"true"=>true,"false"=>false,_=>return Err("Valor booleano inválido".into())};
            let id=p.get_property::<u32>("PlatformProfile").map_err(|e|e.to_string())?;
            fresh(c,ROOT,"xyz.ljones.FanCurves").map_err(|e|e.to_string())?.call("SetFanCurvesEnabled",&(id,enabled))
        }
        _ => return Err("Uso: rog profile|on-ac|on-battery|charge-limit|full-charge|brightness|colour|attr|fans|ppt|fan-curve|fan-defaults".into()),
    };
    result.map_err(|e| e.to_string())
}
pub fn command(args: &[&str]) -> Result<(), String> {
    // `rog osd`: Fn+F5 already changed the profile in the kernel; reread it
    // and show the profile osd.
    if args == ["osd"] {
        refresh();
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        crate::bus::publish("osd", &json!({"kind": "profile", "seq": seq}));
        return Ok(());
    }
    let _guard = ACCESS.lock().unwrap_or_else(|e| e.into_inner());
    let c = Connection::system().map_err(|e| e.to_string())?;
    let result = write(&c, args);
    let mut data = snapshot(&c).unwrap_or_else(|_| json!({"available":false}));
    if let Err(e) = &result {
        data["error"] = json!(e);
    }
    crate::bus::publish("rog", &data);
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn model_deduplicates_only_a_repeated_board_suffix() {
        assert_eq!(
            model_name("ROG Zephyrus G16 GA605KP_GA605KP\n"),
            "ROG Zephyrus G16 GA605KP"
        );
        assert_eq!(model_name("ROG Other_Board"), "ROG Other_Board");
    }
    #[test]
    fn mapping_uses_ids_not_choice_positions() {
        assert_eq!(
            [3, 2, 0, 1].map(profile_name),
            ["Bajo consumo", "Silencioso", "Equilibrado", "Rendimiento"]
        );
        assert_eq!(profile_name(99), "Perfil 99");
    }
    #[test]
    fn curves_preserve_pwm_then_temperature() {
        let v = curve((
            "CPU".into(),
            (0, 30, 60, 90, 120, 150, 200, 255),
            (20, 30, 40, 50, 60, 70, 80, 90),
            true,
        ));
        assert_eq!(v["pwm"][7], 255);
        assert_eq!(v["temp"][0], 20);
        assert_eq!(v["enabled"], true);
    }
    #[test]
    fn firmware_bounds_and_read_only_enforced() {
        let a = json!({"value":50,"min":20,"max":100,"possible":[],"step":5});
        assert!(valid_attr("nv_tgp", &a, 55));
        for (name, n) in [
            ("gpu_mux_mode", 50),
            ("dgpu_disable", 50),
            ("unknown", 50),
            ("nv_tgp", 101),
            ("nv_tgp", 52),
        ] {
            assert!(!valid_attr(name, &a, n));
        }
        assert!(!valid_attr(
            "nv_tgp",
            &json!({"value":null,"min":20,"max":100}),
            50
        ));
        assert!(valid_attr(
            "panel_overdrive",
            &json!({"value":1,"min":-1,"max":-1,"possible":[0,1]}),
            0
        ));
    }
}
