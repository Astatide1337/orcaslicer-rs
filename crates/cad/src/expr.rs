//! CadDocument::bind_expressions. Decimal literals, degree trig and named
//! dimensions. Bound recursion across both expressions and variable references.
use super::*;
use std::{collections::BTreeSet, f64::consts::PI};
struct Scope<'a> {
    vars: &'a Variables,
    values: BTreeMap<String, f64>,
    active: BTreeSet<String>,
}
impl Scope<'_> {
    fn resolve(&mut self, name: &str, depth: usize) -> Result<f64> {
        if name == "pi" {
            return Ok(PI);
        }
        if let Some(&v) = self.values.get(name) {
            return Ok(v);
        }
        if !self.active.insert(name.into()) {
            return Err("Cyclic variable reference");
        }
        let expr = self.vars.get(name).ok_or("Unknown variable")?;
        let v = self.evaluate(expr, depth + 1)?;
        self.active.remove(name);
        self.values.insert(name.into(), v);
        Ok(v)
    }
    fn evaluate(&mut self, text: &str, depth: usize) -> Result<f64> {
        let mut s = text.trim();
        let v = self.parse(&mut s, 0, depth)?;
        if !s.is_empty() {
            return Err("Trailing expression input");
        }
        Ok(v)
    }
    fn parse(&mut self, s: &mut &str, min: u8, depth: usize) -> Result<f64> {
        if depth >= 64 {
            return Err("Expression nested too deeply");
        }
        *s = s.trim_start();
        let mut lhs = match s.as_bytes().first() {
            Some(b'-') => {
                *s = &s[1..];
                -self.parse(s, 3, depth + 1)?
            }
            Some(b'(') => {
                *s = &s[1..];
                let v = self.parse(s, 0, depth + 1)?;
                *s = s.strip_prefix(')').ok_or("Missing closing parenthesis")?;
                v
            }
            Some(b'0'..=b'9' | b'.') => {
                let n = s.bytes().take_while(|b| b.is_ascii_digit() || *b == b'.').count();
                let v = s[..n].parse().map_err(|_| "Invalid number")?;
                *s = &s[n..];
                v
            }
            Some(b'a'..=b'z' | b'A'..=b'Z' | b'_') => {
                let n = s.bytes().take_while(|b| b.is_ascii_alphanumeric() || *b == b'_').count();
                let name = &s[..n];
                *s = s[n..].trim_start();
                if let Some(rest) = s.strip_prefix('(') {
                    *s = rest;
                    let a = self.parse(s, 0, depth + 1)?;
                    let radians = a * PI / 180.;
                    let value = match name {
                        "sin" => radians.sin(),
                        "cos" => radians.cos(),
                        "tan" => radians.tan(),
                        "rad" => radians,
                        "deg" => a * 180. / PI,
                        "abs" => a.abs(),
                        "sqrt" => a.sqrt(),
                        "min" | "max" => {
                            *s = s.strip_prefix(',').ok_or("Missing second argument")?;
                            let b = self.parse(s, 0, depth + 1)?;
                            if name == "min" { a.min(b) } else { a.max(b) }
                        }
                        _ => return Err("Unknown function"),
                    };
                    *s = s.strip_prefix(')').ok_or("Missing closing parenthesis")?;
                    value
                } else {
                    self.resolve(name, depth)?
                }
            }
            _ => return Err("Expected expression operand"),
        };
        loop {
            if !lhs.is_finite() {
                return Err("Non-finite expression");
            }
            *s = s.trim_start();
            let Some(&op) = s.as_bytes().first() else { break };
            let prec = match op {
                b'+' | b'-' => 1,
                b'*' | b'/' => 2,
                _ => break,
            };
            if prec < min {
                break;
            }
            *s = &s[1..];
            let rhs = self.parse(s, prec + 1, depth + 1)?;
            lhs = match op {
                b'+' => lhs + rhs,
                b'-' => lhs - rhs,
                b'*' => lhs * rhs,
                _ if rhs == 0. => return Err("Division by zero"),
                _ => lhs / rhs,
            };
        }
        Ok(lhs)
    }
}
impl Recipe {
    pub fn evaluated(&self) -> Result<Vec<Feature>> {
        let mut scope = Scope { vars: &self.variables, values: BTreeMap::new(), active: BTreeSet::new() };
        for k in self.variables.keys() {
            scope.resolve(k, 0)?;
        }
        let mut features = self.features.clone();
        for f in &mut features {
            for (field, expr) in &f.expr {
                let value = scope.evaluate(expr, 0)?;
                match field.as_str() {
                    "bool_tolerance" => f.bool_tolerance = value,
                    "cut_offset" => f.cut_offset = value,
                    "distance" => f.distance = value,
                    "distance2" => f.distance2 = value,
                    "draft_angle" => f.draft_angle = value,
                    "dressup_size" => f.dressup_size = value,
                    "height" => f.height = value,
                    "helix_height" => f.helix_height = value,
                    "helix_pitch" => f.helix_pitch = value,
                    "helix_radius" => f.helix_radius = value,
                    "helix_taper_deg" => f.helix_taper_deg = value,
                    "hole_cbore_diameter" => f.hole_cbore_diameter = value,
                    "hole_cbore_depth" => f.hole_cbore_depth = value,
                    "hole_csink_angle" => f.hole_csink_angle = value,
                    "hole_csink_diameter" => f.hole_csink_diameter = value,
                    "hole_depth" => f.hole_depth = value,
                    "hole_diameter" => f.hole_diameter = value,
                    "hole_x" => f.hole_x = value,
                    "hole_y" => f.hole_y = value,
                    "import_scale_x" => f.import_scale_x = value,
                    "import_scale_y" => f.import_scale_y = value,
                    "mate_angle" => f.mate_angle = value,
                    "mate_offset" => f.mate_offset = value,
                    "pattern_angle" => f.pattern_angle = value,
                    "pattern_spacing" => f.pattern_spacing = value,
                    "plane_angle_tilt" => f.plane_angle_tilt = value,
                    "plane_offset" => f.plane_offset = value,
                    "plane_u_size" => f.plane_u_size = value,
                    "plane_v_size" => f.plane_v_size = value,
                    "radius" => f.radius = value,
                    "revolve_angle" => f.revolve_angle = value,
                    "rib_depth" => f.rib_depth = value,
                    "rib_thickness" => f.rib_thickness = value,
                    "shell_thickness" => f.shell_thickness = value,
                    "taper_deg" => f.taper_deg = value,
                    "thicken_thickness" => f.thicken_thickness = value,
                    "thread_depth" => f.thread_depth = value,
                    "thread_height" => f.thread_height = value,
                    "thread_pitch" => f.thread_pitch = value,
                    "thread_radius" => f.thread_radius = value,
                    "thread_x" => f.thread_x = value,
                    "thread_y" => f.thread_y = value,
                    "width" => f.width = value,
                    "xf_angle_deg" => f.xf_angle_deg = value,
                    "thread_diameter" => f.thread_radius = 0.5 * value,
                    "pattern_count" => f.pattern_count = value.round() as i32,
                    _ => return Err("Unknown feature parameter"),
                }
            }
        }
        Ok(features)
    }
}
#[test]
fn functions_pi_and_cycle() {
    let mut r = Recipe::default();
    let mut f = Feature::default();
    f.expr.insert("radius".into(), "r".into());
    r.features.push(f);
    for (expr, v) in [("sqrt(16)+abs(-2)", 6.), ("max(3, pi)", PI), ("2*3+sin(90)/2", 6.5), ("deg(rad(45))", 45.)] {
        r.variables.insert("r".into(), expr.into());
        assert!((r.evaluated().unwrap()[0].radius - v).abs() < 1e-6);
    }
    for expr in ["r+1", "1/0", "unknown", "min(1)", "1 2"] {
        r.variables.insert("r".into(), expr.into());
        assert!(r.evaluated().is_err());
    }
}
