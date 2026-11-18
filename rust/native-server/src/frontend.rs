use std::ffi::{CStr, CString};
use weasel_native_protocol::PanelColors;
use weasel_rime_engine::Config as RimeConfig;

pub(crate) fn palette(config: &mut RimeConfig<'_>) -> PanelColors {
    let Some(scheme) = config.get_string(c"style/color_scheme") else {
        return PanelColors::default();
    };
    palette_for(config, &scheme)
}

pub(crate) fn palette_for(config: &mut RimeConfig<'_>, scheme: &str) -> PanelColors {
    let prefix = format!("preset_color_schemes/{scheme}/");
    let mut get = |key: &str| config.get_string(&CString::new(format!("{prefix}{key}")).ok()?);
    let format = get("color_format");
    let mut color = |key, fallback| {
        get(key)
            .as_deref()
            .and_then(|value| parse_color(value, format.as_deref()))
            .unwrap_or(fallback)
    };
    let background = color("back_color", 0xffffff);
    let preedit = color("text_color", 0);
    let selected_preedit = color("hilited_text_color", preedit);
    let preedit_highlight = color("hilited_back_color", background);
    let candidate = color("candidate_text_color", preedit);
    let label = color("label_color", candidate);
    let selected_candidate = color("hilited_candidate_text_color", selected_preedit);
    let selected_label = color("hilited_label_color", selected_candidate);
    PanelColors {
        background,
        border: color("border_color", preedit),
        preedit,
        selected_preedit,
        preedit_highlight,
        candidate,
        label,
        comment: color("comment_text_color", label),
        selected_candidate,
        selected_label,
        selected_comment: color("hilited_comment_text_color", selected_label),
        candidate_highlight: color("hilited_candidate_back_color", preedit_highlight),
    }
}

fn parse_color(value: &str, format: Option<&str>) -> Option<u32> {
    let hex = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
        .or_else(|| value.strip_prefix('#'));
    let (value, has_alpha) = if let Some(hex) = hex {
        let mut code = u32::from_str_radix(hex, 16).ok()?;
        if matches!(hex.len(), 3 | 4) {
            let mut expanded = 0;
            for shift in 0..hex.len() {
                expanded |= (((code >> (4 * shift)) & 15) * 17) << (8 * shift);
            }
            code = expanded;
        }
        (code, matches!(hex.len(), 4 | 7 | 8))
    } else {
        (value.parse::<i32>().ok()? as u32, false)
    };
    let value = match format {
        Some("argb") => (value & 0xff) << 16 | value & 0xff00 | (value >> 16) & 0xff,
        Some("rgba") if has_alpha => value.swap_bytes(),
        Some("rgba") => (value & 0xff) << 16 | value & 0xff00 | (value >> 16) & 0xff,
        _ => value,
    };
    Some(value & 0xff_ffff)
}

pub(crate) fn app_key(application: &str, option: &str) -> CString {
    CString::new(format!("app_options/{application}/{option}")).expect("validated application name")
}

pub(crate) const INLINE: &CStr = c"style/inline_preedit";
pub(crate) const LABEL_FORMAT: &CStr = c"style/label_format";
