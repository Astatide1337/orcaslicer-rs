//! McpControl.cpp local newline-delimited JSON-RPC. Poll nonblocking I/O
//! in the GUI loop, so edits and generation checks run in the same turn.
use super::*;
use orca_cad::{CadFeatureType as Kind, Document, EntityType, ExtrudeEnd, Feature, SketchEntity, SketchPlane};
use serde_json::{Value as Json, json};
use std::{
    fs,
    io::{self, ErrorKind, Read, Write},
    os::unix::{
        fs::{MetadataExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    time::{Duration, Instant},
};

const MAX: usize = 16 << 20;
struct Client {
    socket: UnixStream,
    input: Vec<u8>,
    output: Vec<u8>,
    written: usize,
    last: Instant,
}
pub struct Server {
    listener: UnixListener,
    path: PathBuf,
    identity: (u64, u64),
    client: Option<Client>,
}
fn identity(path: &Path) -> io::Result<(u64, u64)> {
    let m = fs::symlink_metadata(path)?;
    Ok((m.dev(), m.ino()))
}
impl Drop for Server {
    fn drop(&mut self) {
        if identity(&self.path).ok() == Some(self.identity) {
            let _ = fs::remove_file(&self.path);
        }
    }
}
impl Server {
    fn bind(path: PathBuf) -> io::Result<Self> {
        // Never unlink somebody else's socket, symlink or file. Publish only
        // after setting 0600 inside a private directory on the same filesystem.
        let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let dir = tempfile::Builder::new().permissions(fs::Permissions::from_mode(0o700)).tempdir_in(parent)?;
        let private = dir.path().join("s");
        let listener = UnixListener::bind(&private)?;
        listener.set_nonblocking(true)?;
        fs::set_permissions(&private, fs::Permissions::from_mode(0o600))?;
        let id = identity(&private)?;
        fs::hard_link(&private, &path)?;
        Ok(Self { listener, path, identity: id, client: None })
    }
    fn tick(&mut self, app: &mut App) -> io::Result<()> {
        if self.client.is_none() {
            let (socket, _) = self.listener.accept()?;
            socket.set_nonblocking(true)?;
            self.client = Some(Client { socket, input: vec![], output: vec![], written: 0, last: Instant::now() });
        }
        let c = self.client.as_mut().unwrap();
        if c.last.elapsed() > Duration::from_secs(60) {
            self.client = None;
            return Ok(());
        }
        if c.output.is_empty() {
            if !c.input.contains(&b'\n') {
                let mut buf = [0; 65536];
                let n = c.socket.read(&mut buf)?;
                if n == 0 {
                    self.client = None;
                    return Ok(());
                }
                c.last = Instant::now();
                c.input.extend_from_slice(&buf[..n]);
            }
            let nl = c.input.iter().position(|&b| b == b'\n');
            if nl.unwrap_or(c.input.len()) > MAX {
                self.client = None;
                return Ok(());
            }
            let Some(end) = nl else { return Ok(()) };
            let line: Vec<_> = c.input.drain(..=end).collect();
            if end == 0 {
                return Ok(());
            }
            c.output = dispatch(app, &line).to_string().into_bytes();
            c.output.push(b'\n');
            c.written = 0;
        }
        let n = c.socket.write(&c.output[c.written..])?;
        if n == 0 {
            self.client = None;
            return Ok(());
        }
        c.last = Instant::now();
        c.written += n;
        if c.written == c.output.len() {
            c.output.clear()
        }
        Ok(())
    }
}
impl App {
    pub fn start_control(&mut self) {
        if !self.design.enabled {
            return;
        }
        let Some(env) = std::env::var_os("ORCA_CAD_MCP").filter(|v| !v.is_empty()) else { return };
        let path = if env == "1" { PathBuf::from("/tmp/orca-cad-mcp.sock") } else { env.into() };
        match Server::bind(path) {
            Ok(s) => self.control = Some(s),
            Err(e) => self.message = format!("MCP: {e}"),
        }
    }
    pub fn poll_control(&mut self, ctx: &Context) {
        let Some(mut server) = self.control.take() else { return };
        if let Err(e) = server.tick(self)
            && e.kind() != ErrorKind::WouldBlock
        {
            server.client = None;
            self.desktop.log(&format!("MCP: {e}"));
        }
        ctx.request_repaint_after(Duration::from_millis(if server.client.is_some() { 16 } else { 100 }));
        self.control = Some(server)
    }
}
fn dispatch(app: &mut App, line: &[u8]) -> Json {
    let req = serde_json::from_slice::<Json>(line);
    let id = req.as_ref().ok().and_then(|r| r.get("id"));
    let error = |code: i32, msg: &str| json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":msg}});
    let Ok(ref req) = req else { return error(-32700, "parse error") };
    let Some(method) = req["method"].as_str().filter(|s| !s.is_empty()) else { return error(-32600, "missing method") };
    let p = &req["params"];
    if !p.is_object() && !p.is_null() {
        return error(-32602, "params must be an object");
    }
    if let Some(g) = p.get("generation") {
        let Some(g) = g.as_u64() else { return error(-32602, "generation must be an unsigned integer") };
        if g != app.editor.recipes.revision {
            return error(-32010, "stale face/edge ids: re-read describe_scene");
        }
    }
    if !matches!(method, "describe_scene" | "describe_tools" | "sketch_describe")
        && (app.files.modal()
            || app.calibration.is_some()
            || app.desktop.preferences
            || app.settings.profiles.wizard.is_some()
            || app.design.dragging()
            || app.design.draft.is_some() && !method.starts_with("sketch_"))
    {
        return error(-32002, "Design tab busy");
    }
    if !METHODS.contains(&method) {
        return error(-32601, &format!("Unknown method: {method}"));
    }
    match execute(app, method, p) {
        Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
        Err(e) => error(-32000, &e),
    }
}
const METHODS: &[&str] = &[
    "set_variable",
    "set_feature_expr",
    "describe_scene",
    "describe_tools",
    "extrude",
    "revolve",
    "transform",
    "mirror",
    "pattern",
    "sketch_begin",
    "sketch_add",
    "sketch_mirror",
    "sketch_offset",
    "sketch_commit",
    "sketch_cancel",
    "sketch_describe",
    "sketch_select",
    "sketch_delete",
    "sketch_construction",
];
fn plane(p: &Json) -> Result<SketchPlane, String> {
    let mut pl = SketchPlane::default();
    match p.get("plane").and_then(Json::as_str).unwrap_or("XY") {
        "XY" => {}
        "XZ" => {
            pl.normal = [0., 1., 0.];
            pl.y_axis = [0., 0., 1.]
        }
        "YZ" => {
            pl.normal = [1., 0., 0.];
            pl.x_axis = [0., 1., 0.];
            pl.y_axis = [0., 0., 1.]
        }
        _ => return Err("plane must be XY, XZ or YZ".into()),
    }
    Ok(pl)
}
fn describe(d: &Document, generation: u64) -> Result<Json, String> {
    let features = d
        .recipe
        .features
        .iter()
        .enumerate()
        .map(|(i, f)| json!({"index":i,"type":format!("{:?}",f.kind),"name":f.name,"enabled":f.enabled}))
        .collect::<Vec<_>>();
    let mut bodies = Vec::new();
    let mut makers = d.body_features().into_iter().map(|i| &d.recipe.features[i]);
    for (i, b) in d.recompute()?.iter().enumerate() {
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for v in &b.vertices {
            for j in 0..3 {
                // McpControl::describe_scene uses the display TriangleMesh (Vec3f).
                let coordinate = f64::from(v[j] as f32);
                lo[j] = lo[j].min(coordinate);
                hi[j] = hi[j].max(coordinate);
            }
        }
        let key = i as u32;
        let user = d.names.get(&key);
        let maker = makers.next().map(|f| f.name.as_str()).filter(|s| !s.is_empty()).unwrap_or("Body");
        bodies.push(json!({"index":i,"name":user.map_or(maker,String::as_str),"user_name":user.is_some(),"has_color":d.colours.contains_key(&key),"bbox":{"min":lo,"max":hi},"center":([0,1,2].map(|j|(lo[j]+hi[j])*0.5))}));
    }
    Ok(json!({"modeling_origin":d.origin,"features":features,"bodies":bodies,"error":"","generation":generation}))
}
fn number(p: &Json, key: &str, default: f64) -> Result<f64, String> {
    p.get(key).map_or(Ok(default), |v| v.as_f64().ok_or_else(|| format!("{key} must be a number")))
}
fn string_param<'a>(p: &'a Json, key: &str, default: &'a str) -> Result<&'a str, String> {
    let kind = match p.get(key) {
        None => return Ok(default),
        Some(Json::String(value)) => return Ok(value),
        Some(Json::Bool(_)) => "boolean",
        Some(Json::Number(_)) => "number",
        Some(Json::Object(_)) => "object",
        Some(Json::Array(_)) => "array",
        Some(Json::Null) => "null",
    };
    Err(format!("[json.exception.type_error.302] type must be string, but is {kind}"))
}
fn pattern(p: &Json) -> Result<Feature, String> {
    let int = |key: &str, default| {
        p.get(key).map_or(Ok(default), |v| {
            v.as_f64()
                .map(f64::trunc)
                .filter(|&n| n >= i32::MIN as f64 && n <= i32::MAX as f64)
                .map(|n| n as i32)
                .ok_or_else(|| format!("{key} must be an integer"))
        })
    };
    let pattern_count = int("count", 3)?;
    if pattern_count < 1 {
        return Err("count must be >= 1".into());
    }
    Ok(Feature {
        name: "Pattern".into(),
        kind: Kind::Pattern,
        pattern_count,
        pattern_inclusive: true,
        pattern_dir: int("dir", 0)?,
        pattern_spacing: number(p, "spacing", 10.)?,
        pattern_angle: number(p, "angle", 360.)?,
        pattern_circular: p.get("circular").map_or(Ok(false), |v| v.as_bool().ok_or("circular must be boolean"))?,
        ..Default::default()
    })
}
fn body_operation(app: &mut App, method: &str, p: &Json) -> Result<Json, String> {
    let pattern = (method == "pattern").then(|| pattern(p)).transpose()?;
    let fuse = method == "mirror" && string_param(p, "mode", "new")? == "add";
    let mut d = app.editor.design_doc()?;
    let bodies = d.recompute()?.len();
    if bodies == 0 {
        return Err(format!("no body to {method}"));
    }
    let target_body = p
        .get("body")
        .map_or(Ok(-1), |v| v.as_i64().and_then(|i| i32::try_from(i).ok()).ok_or("body must be an integer"))?;
    if target_body >= 0 && target_body as usize >= bodies {
        return Err(format!("body index out of range (have {bodies})"));
    }
    let index = d.recipe.features.len();
    let feature = if method != "transform" {
        if fuse {
            return Err("Mirror boolean requires the solid kernel".into());
        }
        // McpControl::plane_from uses XY even though describe_tools lists XZ.
        let mut pl = match string_param(p, "plane", "XY")? {
            "XZ" | "YZ" => plane(p)?,
            _ => SketchPlane::default(),
        };
        pl.origin = d.origin;
        if let Some(op) = pattern {
            Feature { target_body, plane: pl, ..op }
        } else {
            Feature {
                kind: Kind::Mirror,
                name: "Mirror".into(),
                plane: pl,
                target_body,
                mirror_keep_original: p
                    .get("keep_original")
                    .map_or(Ok(true), |v| v.as_bool().ok_or("keep_original must be boolean"))?,
                ..Default::default()
            }
        }
    } else {
        let xf_copy = p.get("copy").map_or(Ok(false), |v| v.as_bool().ok_or("copy must be boolean"))?;
        Feature {
            kind: Kind::Transform,
            name: "Transform".into(),
            target_body,
            xf_translate: [number(p, "dx", 0.)?, number(p, "dy", 0.)?, number(p, "dz", 0.)?],
            xf_axis: [number(p, "axis_x", 0.)?, number(p, "axis_y", 0.)?, number(p, "axis_z", 1.)?],
            xf_pivot: [number(p, "pivot_x", 0.)?, number(p, "pivot_y", 0.)?, number(p, "pivot_z", 0.)?],
            xf_angle_deg: number(p, "angle", 0.)?,
            xf_copy,
            ..Default::default()
        }
    };
    let adds_body = feature.adds_body();
    d.recipe.features.push(feature);
    let error = app.editor.commit_design(&d).err();
    let ok = error.is_none();
    let mut out = json!({"ok":ok,"bodies":bodies + usize::from(ok && adds_body),"error":error.unwrap_or_default()});
    out[format!("{method}_index")] = json!(index);
    Ok(out)
}
fn operation(app: &mut App, method: &str, p: &Json) -> Result<Json, String> {
    let mut d = app.editor.design_doc()?;
    let mut pl = plane(p)?;
    pl.origin = d.origin;
    let extrude = method == "extrude";
    let mut sketch = Feature { name: "Sketch".into(), plane: pl, ..Default::default() };
    if let Some(profile) = p.get("profile") {
        sketch.profile.points = serde_json::from_value(profile.clone()).map_err(|e| e.to_string())?;
        if sketch.profile.points.len() < 3 {
            return Err("profile needs at least three points".into());
        }
        sketch.profile.closed = true;
    } else {
        sketch.width = number(p, "width", 20.)?;
        sketch.height = number(p, "height", if extrude { 20. } else { 10. })?;
        sketch.radius = 0.;
        if sketch.width <= 0. || sketch.height <= 0. {
            return Err("width and height must be > 0".into());
        }
    }
    let i = d.recipe.features.len();
    let mut op = Feature {
        sketch_ref: i as i32,
        flip: p.get("flip").map_or(Ok(false), |v| v.as_bool().ok_or("flip must be boolean"))?,
        ..Default::default()
    };
    if p.get("boolean").is_some_and(|v| v != "new") {
        return Err("Boolean operations require the solid kernel".into());
    }
    let end = p.get("end").and_then(Json::as_str).unwrap_or("blind");
    if extrude {
        op.kind = Kind::Extrude;
        op.name = "Extrude".into();
        op.distance = number(p, "distance", 10.)?;
        if op.distance <= 0. {
            return Err("distance must be > 0".into());
        }
        op.taper_deg = number(p, "taper", 0.)?;
        op.extrude_end = match end {
            "blind" => ExtrudeEnd::Blind,
            "symmetric" => ExtrudeEnd::Symmetric,
            "two_sided" => {
                op.distance2 = number(p, "distance2", op.distance)?;
                ExtrudeEnd::TwoSided
            }
            "through_all" => ExtrudeEnd::ThroughAll,
            _ => return Err("Unsupported end condition".into()),
        };
    } else {
        op.kind = Kind::Revolve;
        op.name = "Revolve".into();
        op.revolve_angle = number(p, "angle", 360.)?;
        op.revolve_axis = match p.get("axis").map(Json::as_u64) {
            Some(Some(1)) => 1,
            None | Some(Some(0)) => 0,
            _ => return Err("Invalid axis".into()),
        };
    }
    let old = d.recompute()?.len();
    d.recipe.features.extend([sketch, op]);
    let err = app.editor.commit_design(&d).err();
    let mut result = json!({"ok":err.is_none(),"sketch_index":i,"bodies":old+usize::from(err.is_none()),"error":err.unwrap_or_default()});
    result[format!("{method}_index")] = json!(i + 1);
    if extrude {
        result["end"] = json!(end)
    }
    Ok(result)
}
fn point(j: &Json, key: &str) -> Result<[f64; 2], String> {
    let Some(v) = j.get(key) else { return Ok([0.; 2]) };
    let error = || format!("{key} must be [x, y]");
    let xy = v.as_array().filter(|a| a.len() >= 2).ok_or_else(error)?;
    Ok([xy[0].as_f64().ok_or_else(error)?, xy[1].as_f64().ok_or_else(error)?])
}

fn entity(j: &Json) -> Result<SketchEntity, String> {
    let kind = string_param(j, "type", "")?;
    let construction =
        j.get("construction").map_or(Ok(false), |v| v.as_bool().ok_or("construction must be boolean"))?;
    let mut e = SketchEntity { construction, ..Default::default() };
    match kind {
        "line" => {
            e.p0 = point(j, "p0")?;
            e.p1 = point(j, "p1")?;
        }
        "point" => {
            e.kind = EntityType::Point;
            e.p0 = point(j, "p")?;
        }
        "circle" | "arc" => {
            let key = ["center", "centre", "p0"]
                .into_iter()
                .find(|k| j.get(*k).is_some())
                .ok_or_else(|| format!("{kind} needs a 'center' (or 'p0')"))?;
            e.center = point(j, key)?;
            e.radius = number(j, "radius", 0.)?;
            if kind == "arc" {
                e.start_angle = number(j, "start_angle", 0.)?;
                e.end_angle = number(j, "end_angle", 0.)?;
            }
            if e.radius <= 0. {
                return Err(format!("{kind} needs a positive 'radius'"));
            }
            if kind == "circle" {
                e.kind = EntityType::Circle;
                e.p0 = e.center;
            } else {
                e.kind = EntityType::Arc;
                let end = |a: f64| [e.center[0] + e.radius * a.cos(), e.center[1] + e.radius * a.sin()];
                e.p0 = end(e.start_angle);
                e.p1 = end(e.end_angle);
            }
        }
        _ => return Err(format!("unknown entity type '{kind}' (line, arc, circle, point)")),
    }
    Ok(e)
}

fn describe_entity((index, e): (usize, &SketchEntity)) -> Json {
    let mut out = match e.kind {
        EntityType::Line => {
            let [x, y] = [e.p1[0] - e.p0[0], e.p1[1] - e.p0[1]];
            json!({"type":"line","p0":e.p0,"p1":e.p1,"length":(x*x+y*y).sqrt()})
        }
        EntityType::Point => json!({"type":"point","p":e.p0}),
        EntityType::BSpline => json!({"type":"spline","ctrl":e.ctrl,"p0":e.p0,"p1":e.p1}),
        EntityType::Circle | EntityType::Arc | EntityType::Ellipse | EntityType::EllipseArc => {
            let ellipse = matches!(e.kind, EntityType::Ellipse | EntityType::EllipseArc);
            let arc = matches!(e.kind, EntityType::Arc | EntityType::EllipseArc);
            let kind = match (ellipse, arc) {
                (true, true) => "ellipse_arc",
                (true, false) => "ellipse",
                (false, true) => "arc",
                _ => "circle",
            };
            let mut curve = json!({"type":kind,"center":e.center,"radius":e.radius});
            if ellipse {
                curve["rminor"] = json!(e.rminor);
                curve["rotation"] = json!(e.rotation);
            }
            if arc {
                curve["start_angle"] = json!(e.start_angle);
                curve["end_angle"] = json!(e.end_angle);
                curve["p0"] = json!(e.p0);
                curve["p1"] = json!(e.p1);
            }
            curve
        }
    };
    out["index"] = json!(index);
    out["construction"] = json!(e.construction);
    out
}
fn entities(p: &Json) -> Result<Vec<SketchEntity>, String> {
    if let Some(items) = p.get("entities") {
        return items.as_array().ok_or("Expected entities array")?.iter().map(entity).collect();
    }
    if p.get("type").is_some() {
        return Ok(vec![entity(p)?]);
    }
    let rect = p.get("rect").ok_or("sketch_add needs 'entities', a single 'type', or 'rect'")?;
    let error = "rect must be [x0, y0, x1, y1]";
    let a = rect.as_array().filter(|a| a.len() >= 4).ok_or(error)?;
    let [x, y, u, v] = [
        a[0].as_f64().ok_or(error)?,
        a[1].as_f64().ok_or(error)?,
        a[2].as_f64().ok_or(error)?,
        a[3].as_f64().ok_or(error)?,
    ];
    let a = [[x, y], [u, y], [u, v], [x, v]];
    let construction =
        p.get("construction").map_or(Ok(false), |v| v.as_bool().ok_or("construction must be boolean"))?;
    Ok((0..4).map(|i| SketchEntity { p0: a[i], p1: a[(i + 1) % 4], construction, ..Default::default() }).collect())
}
fn execute(app: &mut App, method: &str, p: &Json) -> Result<Json, String> {
    match method {
        "transform" | "mirror" | "pattern" => return body_operation(app, method, p),
        "describe_tools" => return Ok(serde_json::from_str(include_str!("cad-tools.json")).expect("CAD schema")),
        "describe_scene" => return describe(&app.editor.design_doc()?, app.editor.recipes.revision),
        "extrude" | "revolve" => return operation(app, method, p),
        "set_variable" | "set_feature_expr" => {
            let mut d = app.editor.design_doc()?;
            let expr = p["expr"].as_str().ok_or("Expected expr string")?;
            let mut out = if method == "set_variable" {
                let name = p["name"].as_str().ok_or("Expected variable name")?;
                d.recipe.variables.insert(name.into(), expr.into());
                json!({"name":name})
            } else {
                let i = p["feature"].as_u64().ok_or("Expected feature index")? as usize;
                let Some(f) = d.recipe.features.get_mut(i) else {
                    return Ok(json!({"ok":false,"error":"feature index out of range"}));
                };
                let field = p["field"].as_str().ok_or("Expected feature field")?;
                f.expr.insert(field.into(), expr.into());
                json!({"feature":i,"field":field})
            };
            let err = app.editor.commit_design(&d).err();
            out["ok"] = json!(err.is_none());
            out["error"] = json!(err.unwrap_or_default());
            return Ok(out);
        }
        "sketch_begin" => {
            if app.design.draft.is_some() {
                return Err("a sketch is already open".into());
            }
            let pl = plane(p)?;
            app.design.draft = Some(Feature { name: "Sketch".into(), plane: pl, ..Default::default() });
            app.design.selection.clear();
            app.action("go_to_design", &Context::default());
            return Ok(json!({"ok":true,"plane":p.get("plane").and_then(Json::as_str).unwrap_or("XY")}));
        }
        _ => {}
    }
    if method == "sketch_offset" && p.get("distance").is_none() {
        return Err("sketch_offset needs 'distance'".into());
    }
    let draft = app.design.draft.as_mut().ok_or("no sketch is open")?;
    let items = &mut draft.entities;
    let selection = &mut app.design.selection;
    match method {
        "sketch_cancel" => {
            app.design.draft = None;
            Ok(json!({"ok":true}))
        }
        "sketch_commit" => {
            let mut d = app.editor.design_doc()?;
            if !items.is_empty() {
                d.recipe.features.push(draft.clone());
                app.editor.commit_design(&d)?;
            }
            app.design.draft = None;
            Ok(json!({"ok":true,"features":d.recipe.features.len()}))
        }
        "sketch_add" | "sketch_mirror" | "sketch_offset" => {
            let n = items.len();
            let auto_close = app.editor.design_doc()?.auto_close;
            let add = if method != "sketch_add" {
                let ids = if let Some(v) = p.get("entities") {
                    serde_json::from_value::<Vec<i32>>(v.clone())
                        .map_err(|e| e.to_string())?
                        .into_iter()
                        .map(|i| i as usize)
                        .collect()
                } else if selection.is_empty() {
                    (0..n).collect()
                } else {
                    selection.clone()
                };
                let mut src = Vec::new();
                for e in ids.into_iter().filter_map(|i| items.get(i)) {
                    if src.len() >= 4096 {
                        return Err("Too many sketch entities".into());
                    }
                    src.push(e.clone());
                }
                if method == "sketch_offset" {
                    let d = number(p, "distance", 0.)?;
                    if src.is_empty() {
                        return Err("nothing to offset".into());
                    }
                    let out = orca_cad::offset_entities(&src, d, auto_close);
                    if out.is_empty() {
                        return Err("offset produced nothing (ellipses and splines are not offset)".into());
                    }
                    out
                } else {
                    let a = point(p, "axis_a")?;
                    let b = if p.get("axis_b").is_some() { point(p, "axis_b")? } else { [0., 1.] };
                    if src.is_empty() {
                        return Err("nothing to mirror".into());
                    }
                    orca_cad::mirror_entities(src, a, b)
                }
            } else {
                entities(p)?
            };
            if n + add.len() > 4096 {
                return Err("Too many sketch entities".into());
            }
            let added = add.len();
            items.extend(add);
            let constraints = orca_cad::inference::scripted(items, n, &draft.entity_constraints, auto_close)
                .inspect_err(|_| items.truncate(n))?;
            if draft.entity_constraints.len() + constraints.len() > 65_536 {
                items.truncate(n);
                return Err("Too many sketch constraints".into());
            }
            draft.entity_constraints.extend(constraints);
            let mut result = json!({"ok":added!=0,"first_index":if added==0 {-1}else{n as i32},"added":added});
            if method == "sketch_add" {
                result["entities"] = json!(n + added);
            }
            if let Some(dof) = draft.endpoint_dof() {
                result["dof"] = json!(dof);
            }
            Ok(result)
        }
        "sketch_select" | "sketch_delete" | "sketch_construction" => {
            let explicit = p
                .get("entities")
                .map(|v| serde_json::from_value::<Vec<i32>>(v.clone()))
                .transpose()
                .map_err(|e| e.to_string())?;
            if method != "sketch_select" && explicit.as_ref().map_or(selection.is_empty(), Vec::is_empty) {
                return Err("nothing selected and no 'entities' given".into());
            }
            if explicit.is_some() || method == "sketch_select" {
                let mut seen = vec![false; items.len()];
                *selection = explicit
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|v| usize::try_from(v).ok())
                    .filter(|&i| i < items.len() && !std::mem::replace(&mut seen[i], true))
                    .collect();
            }
            selection.retain(|&i| i < items.len());
            if method == "sketch_select" {
                return Ok(json!({"ok":true,"selected":selection.len(),"any":!selection.is_empty()}));
            }
            if method == "sketch_delete" {
                let count = selection.len();
                let mut remap = vec![0i32; items.len()];
                for i in selection.drain(..) {
                    remap[i] = -1;
                }
                let mut next = 0;
                let mut indices = remap.iter_mut();
                items.retain(|_| {
                    let id = indices.next().unwrap();
                    if *id < 0 {
                        return false;
                    }
                    *id = next;
                    next += 1;
                    true
                });
                draft.entity_constraints.retain_mut(|c| {
                    for id in [&mut c.ea, &mut c.eb, &mut c.ec] {
                        if *id < 0 {
                            continue;
                        }
                        *id = remap.get(*id as usize).copied().unwrap_or(-1);
                        if *id < 0 {
                            return false;
                        }
                    }
                    true
                });
                Ok(json!({"ok":true,"removed":count,"entities":items.len()}))
            } else {
                for &i in selection.iter() {
                    items[i].construction ^= true;
                }
                Ok(json!({"ok":!selection.is_empty(),"changed":selection.len()}))
            }
        }
        "sketch_describe" => {
            let ents = items.iter().enumerate().map(describe_entity).collect::<Vec<_>>();
            let mut result = json!({"ok":true,"entities":ents,"constraints":draft.entity_constraints.len(),"selection":selection,"pending":[],"editing":false,"tool":"select"});
            if let Some(dof) = draft.endpoint_dof() {
                result["dof"] = json!(dof);
                result["solve_ok"] = json!(true);
            }
            Ok(result)
        }
        _ => Err("Unsupported method".into()),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn offset_repairs_rectangle_corners_and_preserves_inputs() {
        let mut app = App::new(Path::new(""));
        let mut call =
            |m: &str, p: Json| dispatch(&mut app, json!({"method":m,"params":p,"id":1}).to_string().as_bytes());
        call("sketch_begin", json!({}));
        call("sketch_add", json!({"rect":[0,0,10,20]}));
        assert_eq!(call("sketch_offset", json!({}))["error"]["message"], "sketch_offset needs 'distance'");
        let r = call("sketch_offset", json!({"distance":1.}));
        assert_eq!(r["result"]["added"], 4);
        let rows = call("sketch_describe", json!({}));
        let e = &rows["result"]["entities"];
        assert_eq!(e[0]["p0"], json!([0., 0.]));
        for (i, p) in [[1., 1.], [9., 1.], [9., 19.], [1., 19.]].iter().enumerate() {
            assert_eq!(e[4 + i]["p0"], json!(p));
            assert_eq!(e[4 + i]["p1"], e[4 + (i + 1) % 4]["p0"]);
        }
    }
    #[test]
    fn mirror_continues_a_scripted_chain() {
        let mut app = App::new(Path::new(""));
        let mut call =
            |m: &str, p: Json| dispatch(&mut app, json!({"method":m,"params":p,"id":1}).to_string().as_bytes());
        call("sketch_begin", json!({}));
        call(
            "sketch_add",
            json!({"entities":[{"type":"line","p0":[0.,1.],"p1":[3.,1.]},{"type":"line","p0":[3.,1.],"p1":[0.,4.]}]}),
        );
        assert_eq!(call("sketch_mirror", json!({"entities":[]}))["error"]["message"], "nothing to mirror");
        let r = call("sketch_mirror", json!({}));
        assert_eq!(r["result"]["first_index"], 2);
        assert_eq!(r["result"]["added"], 2);
        let rows = call("sketch_describe", json!({}));
        let e = &rows["result"]["entities"];
        assert_eq!(e[2]["p0"], e[1]["p1"]);
        assert_eq!(e[2]["p1"], json!([-3., 1.]));
        assert_eq!(e[3]["p1"], e[0]["p0"]);
        call("sketch_select", json!({"entities":[2]}));
        let r = call("sketch_mirror", json!({"axis_a":[1.,2.],"axis_b":[1.,2.]}));
        assert_eq!(r["result"]["added"], 1);
        let rows = call("sketch_describe", json!({}));
        assert_eq!(rows["result"]["entities"][4]["p0"], e[2]["p0"]);
    }
    #[test]
    fn scripted_constraints_survive_reindexing() {
        let mut app = App::new(Path::new(""));
        let mut call = |m: &str, p: Json| execute(&mut app, m, &p).unwrap();
        call("sketch_begin", json!({}));
        assert_eq!(call("sketch_add", json!({"rect":[0,0,10,20]}))["dof"], 4);
        let d = call("sketch_describe", json!({}));
        assert_eq!(d["constraints"], 8);
        assert_eq!(d["solve_ok"], true);
        call("sketch_select", json!({"entities":[3,-1,1,3,5]}));
        assert_eq!(call("sketch_describe", json!({}))["selection"], json!([3, 1]));
        assert_eq!(call("sketch_delete", json!({}))["removed"], 2);
        let d = call("sketch_describe", json!({}));
        assert_eq!(d["constraints"], 2);
        assert_eq!(d["dof"], 6);
        assert_eq!(call("sketch_add", json!({"entities":[]}))["first_index"], -1);
        let mut f = app.design.draft.take().unwrap();
        f.solve_sketch().unwrap();
        assert_eq!(f.entity_constraints[1].ea, 1);
        assert_eq!(f.entity_constraints[1].eb, 1);
    }
    #[test]
    fn sketch_entity_roundtrip() {
        let mut app = App::new(Path::new(""));
        execute(&mut app, "sketch_begin", &json!({})).unwrap();
        let mut call = |m: &str, p: Json| execute(&mut app, m, &p);
        let arc = json!({"type":"arc","centre":[2,3],"radius":5,"end_angle":std::f64::consts::FRAC_PI_2});
        let point = json!({"type":"point","p":[4,7,8],"construction":true});
        assert_eq!(
            call("sketch_add", json!({"entities":[point,arc,{"type":"arc","radius":4}]})).unwrap_err(),
            "arc needs a 'center' (or 'p0')"
        );
        assert_eq!(
            call("sketch_add", json!({"entities":[point,arc,{"type":"line","p1":[3,4]}]})).unwrap()["first_index"],
            0
        );
        let result = call("sketch_describe", json!({})).unwrap();
        let e = &result["entities"];
        assert_eq!(e[0], json!({"index":0,"type":"point","p":[4.,7.],"construction":true}));
        assert_eq!(
            e[1],
            json!({"index":1,"type":"arc","construction":false,"center":[2.,3.],"radius":5.,"p0":[7.,3.],"p1":[2.0000000000000004,8.],"start_angle":0.,"end_angle":std::f64::consts::FRAC_PI_2})
        );
        assert_eq!(e[2]["length"], 5.);
        assert_eq!(
            call("sketch_add", json!({"type":"arc","p0":[0,0],"radius":0})).unwrap_err(),
            "arc needs a positive 'radius'"
        );
    }
    #[test]
    fn private_socket_preserves_existing_and_replaced_files() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("cad.sock");
        fs::write(&path, b"prior").unwrap();
        assert!(Server::bind(path.clone()).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"prior");
        fs::remove_file(&path).unwrap();
        let server = Server::bind(path.clone()).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        fs::remove_file(&path).unwrap();
        fs::write(&path, b"other").unwrap();
        drop(server);
        assert_eq!(fs::read(&path).unwrap(), b"other");
        fs::remove_file(&path).unwrap();
        drop(Server::bind(path.clone()).unwrap());
        assert!(!path.exists());
    }
    #[test]
    fn patterns_can_separate_rotated_solids_with_overlapping_bounds() {
        let mut app = App::new(Path::new(""));
        let mut call =
            |m: &str, p: Json| dispatch(&mut app, json!({"method":m,"params":p,"id":1}).to_string().as_bytes());
        assert_eq!(call("extrude", json!({"width":10,"height":1,"distance":2}))["result"]["ok"], true);
        assert_eq!(call("transform", json!({"angle":45}))["result"]["ok"], true);
        let before = call("describe_scene", json!({}));
        assert_eq!(call("pattern", json!({"count":2,"spacing":1}))["result"]["ok"], false);
        assert_eq!(call("describe_scene", json!({})), before);
        assert_eq!(call("pattern", json!({"count":2,"spacing":3}))["result"]["ok"], true);
        assert_eq!(call("pattern", json!({"count":3.0,"spacing":25}))["result"]["ok"], true);
        let bodies = app.editor.design_doc().unwrap().recompute().unwrap();
        assert_eq!(bodies.len(), 1);
        assert_eq!(bodies[0].volume, 120.);
        assert_eq!(bodies[0].triangles.len(), 72);
    }
    #[test]
    fn patterns_use_the_target_and_plane_and_include_partial_sweep_endpoints() {
        let mut app = App::new(Path::new(""));
        let mut call =
            |m: &str, p: Json| dispatch(&mut app, json!({"method":m,"params":p,"id":1}).to_string().as_bytes());
        assert_eq!(call("pattern", json!({"count":0}))["error"]["message"], "count must be >= 1");
        assert_eq!(call("pattern", json!({}))["error"]["message"], "no body to pattern");
        assert_eq!(call("extrude", json!({"width":4,"height":6,"distance":2}))["result"]["ok"], true);
        assert_eq!(call("transform", json!({"copy":true,"dx":20}))["result"]["ok"], true);
        assert_eq!(
            call("pattern", json!({"body":0,"plane":"XZ","dir":1}))["result"],
            json!({"ok":true,"pattern_index":3,"bodies":2,"error":""})
        );
        assert_eq!(call("pattern", json!({"circular":true,"angle":180}))["result"]["ok"], true);
        let scene = call("describe_scene", json!({}));
        let bodies = &scene["result"]["bodies"];
        assert_eq!(bodies[0]["bbox"], json!({"min":[-2.,-3.,0.],"max":[2.,3.,22.]}));
        assert_eq!(bodies[1]["bbox"], json!({"min":[-22.,-3.,0.],"max":[22.,22.,2.]}));
        assert_eq!(call("pattern", json!({"count":0}))["error"]["code"], -32000);
        assert_eq!(call("describe_scene", json!({})), scene);
    }
    #[test]
    fn mirror_replacement_appends_after_removing_the_target() {
        let mut app = App::new(Path::new(""));
        let mut call =
            |m: &str, p: Json| dispatch(&mut app, json!({"method":m,"params":p,"id":1}).to_string().as_bytes());
        assert_eq!(call("mirror", json!({}))["error"]["message"], "no body to mirror");
        assert_eq!(call("extrude", json!({"distance":5}))["result"]["ok"], true);
        assert_eq!(call("transform", json!({"dx":30,"dy":10,"copy":true}))["result"]["bodies"], 2);
        assert_eq!(
            call("mirror", json!({"body":0,"keep_original":false}))["result"],
            json!({"ok":true,"mirror_index":3,"bodies":2,"error":""})
        );
        assert_eq!(call("mirror", json!({"body":0,"plane":"YZ"}))["result"]["bodies"], 3);
        assert_eq!(call("mirror", json!({"plane":"XZ"}))["result"]["bodies"], 4);
        let scene = call("describe_scene", json!({}));
        let bodies = &scene["result"]["bodies"];
        assert_eq!(bodies[0]["bbox"]["min"], json!([20., 0., 0.]));
        assert_eq!(bodies[0]["name"], "Transform");
        assert_eq!(bodies[1]["name"], "Mirror");
        assert_eq!(bodies[1]["bbox"]["min"], json!([-10., -10., -5.]));
        assert_eq!(bodies[2]["bbox"]["min"], json!([-40., 0., 0.]));
        assert_eq!(bodies[3]["bbox"]["min"], json!([-40., -20., 0.]));
        for invalid in [json!({"plane":false,"keep_original":false}), json!({"mode":false,"keep_original":false})] {
            assert_eq!(
                call("mirror", invalid)["error"],
                json!({"code":-32000,"message":"[json.exception.type_error.302] type must be string, but is boolean"})
            );
            assert_eq!(call("describe_scene", json!({})), scene);
        }
        assert_eq!(call("mirror", json!({"body":4}))["error"]["code"], -32000);
        assert_eq!(call("describe_scene", json!({})), scene);
    }
    #[test]
    fn transform_targets_and_copy_are_atomic() {
        let mut app = App::new(Path::new(""));
        let mut call =
            |m: &str, p: Json| dispatch(&mut app, json!({"method":m,"params":p,"id":1}).to_string().as_bytes());
        assert_eq!(call("transform", json!({}))["error"]["message"], "no body to transform");
        assert_eq!(call("extrude", json!({"distance":5}))["result"]["ok"], true);
        assert_eq!(call("transform", json!({"body":1}))["error"]["message"], "body index out of range (have 1)");
        assert_eq!(
            call("transform", json!({"dx":30,"copy":true}))["result"],
            json!({"ok":true,"transform_index":2,"bodies":2,"error":""})
        );
        assert_eq!(call("transform", json!({"dy":6}))["result"]["ok"], true);
        assert_eq!(call("transform", json!({"body":0,"dz":2}))["result"]["ok"], true);
        let scene = call("describe_scene", json!({}));
        let bodies = &scene["result"]["bodies"];
        assert_eq!(bodies[0]["bbox"]["max"], json!([10., 10., 7.]));
        assert_eq!(bodies[1]["bbox"]["min"], json!([20., -4., 0.]));
        assert_eq!(bodies[1]["name"], "Transform");
        assert_eq!(
            call("transform", json!({"axis_z":0,"angle":90}))["result"],
            json!({"ok":false,"transform_index":5,"bodies":2,"error":"transform: rotation axis is degenerate"})
        );
        assert_eq!(call("describe_scene", json!({})), scene);
        assert_eq!(call("transform", json!({"axis_z":0,"angle":1e-12,"pivot_y":1e30}))["result"]["ok"], true);
        assert_eq!(&call("describe_scene", json!({}))["result"]["bodies"], bodies);
    }
    #[test]
    fn rotated_bounds_use_display_mesh_precision() {
        let mut app = App::new(Path::new(""));
        let mut call =
            |m: &str, p: Json| dispatch(&mut app, json!({"method":m,"params":p,"id":1}).to_string().as_bytes());
        assert_eq!(call("extrude", json!({"height":10,"distance":5}))["result"]["ok"], true);
        assert_eq!(call("transform", json!({"dx":30,"dy":6}))["result"]["ok"], true);
        assert_eq!(call("transform", json!({"angle":90,"pivot_x":30,"pivot_y":6,"dx":4}))["result"]["ok"], true);
        let scene = call("describe_scene", json!({}));
        assert_eq!(scene["result"]["bodies"][0]["bbox"], json!({"min":[29.,-4.,0.],"max":[39.,16.,5.]}));
    }

    #[test]
    fn requests_are_atomic_and_generation_checked() {
        let mut app = App::new(Path::new(""));
        let mut call =
            |m: &str, p: Json| dispatch(&mut app, json!({"method":m,"params":p,"id":1}).to_string().as_bytes());
        assert_eq!(call("extrude", json!({"distance":5}))["result"]["ok"], true);
        let scene = call("describe_scene", json!({}));
        assert_eq!(scene["result"]["bodies"][0]["bbox"]["max"], json!([10., 10., 5.]));
        assert_eq!(call("extrude", json!({"generation":0}))["error"]["code"], -32010);
        assert_eq!(call("extrude", json!({"generation":"x"}))["error"]["code"], -32602);
        assert_eq!(call("revolve", json!({}))["result"]["ok"], false);
        assert_eq!(call("describe_scene", json!({})), scene);
        assert_eq!(call("fillet", json!({}))["error"]["code"], -32601);
    }
}
