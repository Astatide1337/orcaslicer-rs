//! VFA_Test_Dlg::on_start. Show the proposed values before replacing the project.
use super::{Adjustment, DynamicConfig, Language, Params};

pub(super) struct Notice {
    pub text: String,
    pub question: bool,
}

pub(super) fn notice(
    cat: &Language,
    c: &DynamicConfig,
    p: &Params,
    auto: bool,
    adjustment: Adjustment,
) -> Option<Notice> {
    let at = |key| c.floats(key).and_then(|v| v.get(p.extruder).or(v.last())).copied().unwrap_or_default();
    let max = at("filament_max_volumetric_speed");
    let text = match adjustment {
        Adjustment::None => return None,
        Adjustment::ReducedHeight(h) => cat
            .tr(concat!(
                "The end speed (%.0f mm/s) exceeds the filament's maximum volumetric speed ",
                "(%.1f mm³/s) at the default layer height (%.2f mm).\n\n",
                "The layer height has been reduced to %.2f mm (a value used by this printer's ",
                "profiles) so the tower can reach the requested speed."
            ))
            .replacen("%.2f", &cat.number(&format!("{:.2}", at("nozzle_diameter") / 2.)), 1)
            .replace("%.2f", &cat.number(&format!("{h:.2}"))),
        Adjustment::ConfirmLowerSpeed { height, end } => cat
            .tr(concat!(
                "Even at the smallest layer height used by this printer's profiles (%.2f mm) the ",
                "end speed (%.0f mm/s) exceeds the filament's maximum volumetric speed ",
                "(%.1f mm³/s).\n\n",
                "The layer height will be set to %.2f mm and the end speed lowered to %.0f mm/s.\n\n",
                "Continue?"
            ))
            .replace("%.2f", &cat.number(&format!("{height:.2}")))
            .replacen("%.0f", &format!("{:.0}", p.end), 1)
            .replace("%.0f", &format!("{end:.0}")),
        Adjustment::ConfirmClamping { limit } => {
            let question = if !p.nozzle_based_resize {
                "Enable \"Auto-scale for nozzle\" and \"Auto-adjust\" to fix this automatically, or continue anyway?"
            } else if !auto {
                "Enable \"Auto-adjust\" to fix this automatically, or continue anyway?"
            } else {
                "Continue anyway?"
            };
            cat.tr(concat!(
                "The end speed (%.0f mm/s) exceeds the filament's maximum volumetric speed ",
                "(%.1f mm³/s), which limits the outer wall to about %.0f mm/s at this line width and ",
                "layer height.\nSpeeds above this will be clamped, so the upper blocks of the tower ",
                "will not print at the requested speed.\n\n%s"
            ))
            .replacen("%.0f", &format!("{:.0}", p.end), 1)
            .replace("%.0f", &format!("{limit:.0}"))
            .replace("%s", cat.tr(question))
        }
    };
    let text = text.replace("%.0f", &format!("{:.0}", p.end)).replace("%.1f", &cat.number(&format!("{max:.1}")));
    Some(Notice { text, question: !matches!(adjustment, Adjustment::ReducedHeight(_)) })
}
