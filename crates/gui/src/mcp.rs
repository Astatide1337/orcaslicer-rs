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
        if g != app.editor.revision {
            return error(-32010, "stale face/edge ids: re-read describe_scene");
        }
    }
    if !matches!(method, "describe_scene" | "describe_tools" | "sketch_describe")
        && (app.files.modal()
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
fn entity(j: &Json) -> Result<SketchEntity, String> {
    let construction =
        j.get("construction").map_or(Ok(false), |v| v.as_bool().ok_or("construction must be boolean"))?;
    let point = |v: &Json| serde_json::from_value::<[f64; 2]>(v.clone()).map_err(|_| "Expected point [x,y]");
    match j["type"].as_str() {
        Some("line") => {
            Ok(SketchEntity { p0: point(&j["p0"])?, p1: point(&j["p1"])?, construction, ..Default::default() })
        }
        Some("circle") => {
            let center = point(j.get("center").or_else(|| j.get("centre")).unwrap_or(&j["p0"]))?;
            let radius = number(j, "radius", 0.)?;
            if radius <= 0. {
                return Err("circle needs a positive 'radius'".into());
            }
            Ok(SketchEntity {
                kind: EntityType::Circle,
                center,
                p0: center,
                radius,
                construction,
                ..Default::default()
            })
        }
        _ => Err("Only line and circle entities are supported".into()),
    }
}
fn entities(p: &Json) -> Result<Vec<SketchEntity>, String> {
    if let Some(items) = p.get("entities") {
        return items.as_array().ok_or("Expected entities array")?.iter().map(entity).collect();
    }
    if p.get("type").is_some() {
        return Ok(vec![entity(p)?]);
    }
    let [x, y, u, v]: [f64; 4] =
        serde_json::from_value(p["rect"].clone()).map_err(|_| "rect must be [x0, y0, x1, y1]")?;
    let a = [[x, y], [u, y], [u, v], [x, v]];
    let construction =
        p.get("construction").map_or(Ok(false), |v| v.as_bool().ok_or("construction must be boolean"))?;
    Ok((0..4).map(|i| SketchEntity { p0: a[i], p1: a[(i + 1) % 4], construction, ..Default::default() }).collect())
}
fn execute(app: &mut App, method: &str, p: &Json) -> Result<Json, String> {
    match method {
        "transform" | "mirror" | "pattern" => return body_operation(app, method, p),
        "describe_tools" => return Ok(serde_json::from_str(include_str!("cad-tools.json")).expect("CAD schema")),
        "describe_scene" => return describe(&app.editor.design_doc()?, app.editor.revision),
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
        "sketch_add" => {
            let add = entities(p)?;
            let n = items.len();
            if n + add.len() > 4096 {
                return Err("Too many sketch entities".into());
            }
            items.extend(add);
            Ok(json!({"ok":true,"first_index":n,"added":items.len()-n,"entities":items.len()}))
        }
        "sketch_select" | "sketch_delete" | "sketch_construction" => {
            if let Some(v) = p.get("entities") {
                let ids: std::collections::BTreeSet<usize> =
                    serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
                if ids.iter().any(|&i| i >= items.len()) {
                    return Err("Invalid entity index".into());
                }
                *selection = ids;
            } else if method == "sketch_select" {
                selection.clear();
            }
            if method == "sketch_select" {
                return Ok(json!({"ok":true,"selected":selection.len(),"any":!selection.is_empty()}));
            }
            if selection.is_empty() {
                return Err("nothing selected and no 'entities' given".into());
            }
            if method == "sketch_delete" {
                let count = selection.len();
                for &i in selection.iter().rev() {
                    items.remove(i);
                }
                selection.clear();
                Ok(json!({"ok":true,"removed":count,"entities":items.len()}))
            } else {
                for &i in selection.iter() {
                    items[i].construction ^= true
                }
                Ok(json!({"ok":true,"changed":selection.len()}))
            }
        }
        "sketch_describe" => {
            let ents=items.iter().enumerate().map(|(i,e)|if e.kind==EntityType::Circle{json!({"index":i,"type":"circle","construction":e.construction,"center":e.center,"radius":e.radius})}else{json!({"index":i,"type":"line","construction":e.construction,"p0":e.p0,"p1":e.p1,"length":(e.p0[0]-e.p1[0]).hypot(e.p0[1]-e.p1[1])})}).collect::<Vec<_>>();
            Ok(
                json!({"ok":true,"entities":ents,"constraints":draft.entity_constraints.len(),"selection":selection,"pending":[],"editing":false,"tool":"select"}),
            )
        }
        _ => Err("Unsupported method".into()),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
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
