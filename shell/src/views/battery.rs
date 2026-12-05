//! Aylur's battery.js glyphs and bar colors, shared with the date menu.
use crate::theme::{self, fg, green, red};
use crate::ui::Color;
use serde_json::Value;

pub(super) struct Battery<'a> {
    pub percent: f64,
    pub status: &'a str,
    seconds: Option<u64>,
}

impl<'a> Battery<'a> {
    pub fn from_sys(sys: &'a Value) -> Option<Self> {
        let b = sys.get("battery")?;
        Some(Self {
            percent: b.get("percent")?.as_f64()?.clamp(0.0, 100.0),
            status: b.get("status").and_then(Value::as_str).unwrap_or("Unknown"),
            seconds: b.get("seconds_remaining").and_then(Value::as_u64),
        })
    }

    pub fn low(&self) -> bool {
        self.percent < 20.0 && self.status == "Discharging"
    }

    pub fn icon(&self) -> &'static str {
        let icons = ["󰁺", "󰁻", "󰁼", "󰁽", "󰁾", "󰁿", "󰂀", "󰂁", "󰂂", "󰁹"];
        let charging = ["󰢜", "󰂆", "󰂇", "󰂈", "󰢝", "󰂉", "󰢞", "󰂊", "󰂋", "󰂅"];
        let i = ((self.percent / 10.0).round() as usize)
            .saturating_sub(1)
            .min(9);
        if self.status == "Full" || (self.status == "Charging" && self.percent == 100.0) {
            "󰂄"
        } else if self.status == "Charging" {
            charging[i]
        } else if self.percent < 10.0 {
            "󱃍"
        } else {
            icons[i]
        }
    }

    pub fn bar_color(&self) -> Color {
        if self.low() {
            red()
        } else if self.status == "Charging" || self.status == "Full" {
            green()
        } else {
            fg()
        }
    }

    pub fn ring_color(&self) -> Color {
        if self.low() {
            red()
        } else {
            theme::accent()
        }
    }

    pub fn tooltip(&self) -> String {
        let mut tip = format!("Battery {:.0}% — {}", self.percent, self.status);
        if let Some(seconds) = self.seconds {
            let minutes = seconds / 60;
            let kind = if self.status == "Charging" {
                "until full"
            } else {
                "remaining"
            };
            tip.push_str(&format!(" — {}h {:02}m {kind}", minutes / 60, minutes % 60));
        }
        tip
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn status_and_thresholds() {
        assert!(Battery::from_sys(&json!({})).is_none());
        assert!(Battery::from_sys(&json!({"battery":null})).is_none());
        for (status, percent, low, icon) in [
            ("Not charging", 80, false, "󰂁"),
            ("Discharging", 15, true, "󰁻"),
            ("Discharging", 20, false, "󰁻"),
            ("Charging", 50, false, "󰢝"),
            ("Full", 100, false, "󰂄"),
        ] {
            let sys =
                json!({"battery":{"percent":percent,"status":status,"seconds_remaining":5400}});
            let b = Battery::from_sys(&sys).unwrap();
            assert_eq!(b.low(), low);
            assert_eq!(b.icon(), icon);
            assert!(b.tooltip().contains("1h 30m"));
        }
    }
}
