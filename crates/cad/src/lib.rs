//! Native Design tab recipe. Cereal binary archives on little-endian platforms.
use std::collections::BTreeMap;
pub type Variables = BTreeMap<String, String>;
pub type Result<T> = std::result::Result<T, &'static str>;
mod expr;
mod offset;
mod plan;
pub use plan::{Plan, Reject, plan_constraint};
/// Stand-ins for the sketch axes where a constraint names an entity.
pub const AXIS_X: i32 = -3;
pub const AXIS_Y: i32 = -4;
mod reflect;
mod sketch_ops;
pub use offset::offset_entities;
pub use sketch_ops::{
    array_entities, chamfer_lines, corner_of, extend_entity, fillet_lines, transform_entities, trim_entity,
};
mod solver;
pub use reflect::mirror_entities;
pub use solver::solve;
trait Wire: Sized {
    fn write(&self, b: &mut Vec<u8>);
    fn read(r: &mut &[u8]) -> Result<Self>;
}
fn take<'a>(r: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    let (data, rest) = r.split_at_checked(n).ok_or("Truncated CAD recipe")?;
    *r = rest;
    Ok(data)
}
macro_rules! numbers {($($t:ty),*)=>{$(impl Wire for $t{
 fn write(&self,b:&mut Vec<u8>){b.extend(self.to_le_bytes());}
 fn read(r:&mut &[u8])->Result<Self>{Ok(Self::from_le_bytes(take(r,size_of::<Self>())?.try_into().unwrap()))}
})*}}
numbers!(u8, u32, i32, u64, f32, f64);
impl Wire for bool {
    fn write(&self, b: &mut Vec<u8>) {
        b.push(*self as u8);
    }
    fn read(r: &mut &[u8]) -> Result<Self> {
        match u8::read(r)? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err("Invalid boolean"),
        }
    }
}
impl<T: Wire + Default + Copy, const N: usize> Wire for [T; N] {
    fn write(&self, b: &mut Vec<u8>) {
        for v in self {
            v.write(b)
        }
    }
    fn read(r: &mut &[u8]) -> Result<Self> {
        let mut a = [T::default(); N];
        for v in &mut a {
            *v = T::read(r)?;
        }
        Ok(a)
    }
}
impl<T: Wire> Wire for Vec<T> {
    fn write(&self, b: &mut Vec<u8>) {
        (self.len() as u64).write(b);
        for v in self {
            v.write(b)
        }
    }
    fn read(r: &mut &[u8]) -> Result<Self> {
        let n = u64::read(r)?;
        if n > r.len() as u64 {
            return Err("Invalid vector length");
        }
        let mut out = Vec::new();
        for _ in 0..n {
            out.push(T::read(r)?)
        }
        Ok(out)
    }
}
impl Wire for String {
    fn write(&self, b: &mut Vec<u8>) {
        (self.len() as u64).write(b);
        b.extend(self.as_bytes());
    }
    fn read(r: &mut &[u8]) -> Result<Self> {
        let n = u64::read(r)?;
        std::str::from_utf8(take(r, n as usize)?).map(str::to_owned).map_err(|_| "Invalid UTF-8")
    }
}
impl<K: Wire + Ord, V: Wire> Wire for BTreeMap<K, V> {
    fn write(&self, b: &mut Vec<u8>) {
        (self.len() as u64).write(b);
        for (k, v) in self {
            k.write(b);
            v.write(b)
        }
    }
    fn read(r: &mut &[u8]) -> Result<Self> {
        let mut m = Self::new();
        for _ in 0..u64::read(r)? {
            m.insert(K::read(r)?, V::read(r)?);
        }
        Ok(m)
    }
}
macro_rules! choices{($name:ident {$($v:ident),*})=>{
 #[derive(Clone,Copy,Debug,PartialEq,Eq)] #[repr(i32)] pub enum $name{$($v),*}
 impl Wire for $name{
 fn write(&self,b:&mut Vec<u8>){(*self as i32).write(b)}
 fn read(r:&mut &[u8])->Result<Self>{let i=i32::read(r)?;[$(Self::$v),*].get(i as usize).copied().ok_or("Unknown CAD enum")}
 }
}}
macro_rules! record{($name:ident {$($field:ident:$t:ty=$value:expr,)*})=>{
 #[derive(Clone,Debug,PartialEq)] pub struct $name{$(pub $field:$t,)*}
 impl Default for $name{fn default()->Self{Self{$($field:$value,)*}}}
 impl Wire for $name{
 fn write(&self,b:&mut Vec<u8>){$(self.$field.write(b);)*}
 fn read(r:&mut &[u8])->Result<Self>{Ok(Self{$($field:<$t>::read(r)?,)*})}
 }
}}
// The flat v4 prefix is frozen. Later versions frame each feature
// independently, so missing trailing fields can retain their defaults.
macro_rules! feature {
    ($($old:ident:$t:ty=$v:expr,)* ; $($new:ident:$u:ty=$w:expr,)*) => {
        record!(Feature { $($old:$t=$v,)* $($new:$u=$w,)* });
        impl Feature {
            fn read_record(r:&mut &[u8],flat:bool)->Result<Self>{
                let mut f=Self::default();
                $(if !flat && r.is_empty(){return Ok(f)}
                  f.$old=<$t>::read(r)?;)*
                if !flat{
                    $(if r.is_empty(){return Ok(f)}
                      f.$new=<$u>::read(r)?;)*
                }
                Ok(f)
            }
        }
    }
}
include!("schema.rs");
choices!(EntityType { Line, Arc, Circle, Point, Ellipse, EllipseArc, BSpline });
record!(SketchPlane {
    origin: [f64; 3] = [0.; 3],
    normal: [f64; 3] = [0., 0., 1.],
    x_axis: [f64; 3] = [1., 0., 0.],
    y_axis: [f64; 3] = [0., 1., 0.],
});
record!(SketchProfile{points:Vec<[f64;2]> = Vec::new(),closed:bool=false,});
record!(SketchEntity{kind:EntityType=EntityType::Line,p0:[f64;2]=[0.;2],p1:[f64;2]=[0.;2],center:[f64;2]=[0.;2],radius:f64=0.,start_angle:f64=0.,end_angle:f64=0.,construction:bool=false,rminor:f64=0.,rotation:f64=0.,ctrl:Vec<[f64;2]> = Vec::new(),});
record!(SketchConstraintDef {
    kind: SketchConstraintType = SketchConstraintType::Coincident,
    a: i32 = -1,
    b: i32 = -1,
    c: i32 = -1,
    d: i32 = -1,
    value: f64 = 0.,
});
record!(SketchEntityConstraintDef {
    kind: SketchConstraintType = SketchConstraintType::Coincident,
    ea: i32 = -1,
    eb: i32 = -1,
    ra: SketchPointRole = SketchPointRole::P0,
    rb: SketchPointRole = SketchPointRole::P0,
    value: f64 = 0.,
    ec: i32 = -1,
    rc: SketchPointRole = SketchPointRole::P0,
});
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recipe {
    pub features: Vec<Feature>,
    pub variables: Variables,
}
#[derive(Clone, Debug)]
pub struct Document {
    pub recipe: Recipe,
    pub names: BTreeMap<u32, String>,
    pub colours: BTreeMap<u32, [f32; 4]>,
    pub origin: [f64; 3],
    pub auto_close: bool,
    undo: Vec<Recipe>,
    redo: Vec<Recipe>,
}
impl Default for Document {
    fn default() -> Self {
        Self {
            recipe: Recipe::default(),
            names: BTreeMap::new(),
            colours: BTreeMap::new(),
            origin: [0.; 3],
            auto_close: true,
            undo: vec![],
            redo: vec![],
        }
    }
}
fn frame(b: &mut Vec<u8>, write: impl FnOnce(&mut Vec<u8>)) {
    let i = b.len();
    0u32.write(b);
    write(b);
    let len = (b.len() - i - 4) as u32;
    b[i..i + 4].copy_from_slice(&len.to_le_bytes());
}
fn block<'a>(r: &mut &'a [u8]) -> Result<&'a [u8]> {
    let n = u32::read(r)?;
    take(r, n as usize)
}
impl Document {
    pub fn checkpoint(&mut self) {
        if self.undo.len() == 200 {
            self.undo.remove(0);
        }
        self.undo.push(self.recipe.clone());
        self.redo.clear();
    }
    pub fn undo(&mut self) -> bool {
        let Some(old) = self.undo.pop() else { return false };
        self.redo.push(std::mem::replace(&mut self.recipe, old));
        true
    }
    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else { return false };
        self.undo.push(std::mem::replace(&mut self.recipe, next));
        true
    }
    pub fn encode(&self) -> Vec<u8> {
        let mut b = vec![];
        6u32.write(&mut b);
        (self.recipe.features.len() as u32).write(&mut b);
        for f in &self.recipe.features {
            frame(&mut b, |b| f.write(b))
        }
        frame(&mut b, |b| self.recipe.variables.write(b));
        frame(&mut b, |b| self.names.write(b));
        frame(&mut b, |b| {
            self.origin.write(b);
            self.colours.write(b);
            self.auto_close.write(b)
        });
        b
    }
    pub fn decode(mut r: &[u8]) -> Result<Self> {
        let version = u32::read(&mut r)?;
        let mut d = Self::default();
        if version == 4 {
            for _ in 0..u64::read(&mut r)? {
                d.recipe.features.push(Feature::read_record(&mut r, true)?);
            }
            d.recipe.variables = Variables::read(&mut r)?;
            if !r.is_empty() {
                return Err("Unexpected v4 recipe data");
            }
            return Ok(d);
        }
        if version < 4 {
            return Err("older version of CAD recipe (v3 or earlier)");
        }
        if version > 6 {
            return Err("CAD recipe saved with a newer version");
        }
        for _ in 0..u32::read(&mut r)? {
            let mut bytes = block(&mut r)?;
            d.recipe.features.push(Feature::read_record(&mut bytes, false)?);
            if !bytes.is_empty() {
                return Err("Unsupported feature fields");
            }
        }
        d.recipe.variables = Variables::read(&mut block(&mut r)?)?;
        if !r.is_empty() {
            d.names = BTreeMap::read(&mut block(&mut r)?)?;
        }
        if !r.is_empty() {
            let mut x = block(&mut r)?;
            d.origin = Wire::read(&mut x)?;
            d.colours = Wire::read(&mut x)?;
            if !x.is_empty() {
                d.auto_close = bool::read(&mut x)?
            }
        }
        Ok(d)
    }
}
mod combine;
mod exchange;
mod mass;
mod shells;
mod solid;
mod topology;
pub use exchange::{Import, step_text};
pub use solid::Body;
pub use topology::{Edge, Face, Topology};
pub mod import;
pub mod inference;
mod prism;
pub mod standards;
impl Document {
    pub fn clear(&mut self) {
        *self = Self::default()
    }
    pub fn preview(&self, candidate: Feature) -> Result<Vec<Body>> {
        let mut tmp = Self { recipe: self.recipe.clone(), ..Default::default() };
        tmp.recipe.features.push(candidate);
        tmp.recompute()
    }
}
