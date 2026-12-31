//! PresetCacheFormat.cpp, cereal binary archive on little-endian targets.
use super::*;
use orca_config::{ConfigOption, FloatOrPercent, OptionType, SubstitutionRule, defs::PRINT_CONFIG};
use std::io::Read;

const MAGIC: u32 = 0x4f52435a;
const VERSION: u32 = 2;
const MAX_BODY: u64 = 32 * 1024 * 1024;
pub(super) const KINDS: [Kind; 3] = [Kind::Process, Kind::Filament, Kind::Machine];

pub(super) struct Vendor {
    pub vendor: VendorProfile,
    // Declaration order matters when writing the archive.
    pub models: Vec<(String, PrinterModel)>,
    pub entries: [Vec<Entry>; 3],
    pub errors: u64,
}
pub(super) struct Entry {
    pub name: String,
    pub path: String,
    pub src: DynamicConfig,
    pub inherits: String,
    pub includes: Vec<String>,
    pub description: String,
    pub instantiation: String,
    pub setting_id: String,
    pub filament_id: String,
    pub renamed_from: Vec<String>,
}

type Input<'a> = &'a [u8];
fn take<'a>(input: &mut Input<'a>, len: usize) -> Result<&'a [u8]> {
    input.split_off(..len).ok_or_else(|| "truncated preset cache".into())
}
trait Wire: Sized {
    fn read(input: &mut Input) -> Result<Self>;
    fn write(&self, out: &mut Vec<u8>);
}
macro_rules! numbers {
    ($($t:ty),*)=>{$(impl Wire for $t {
        fn read(input:&mut Input)->Result<Self>{Ok(Self::from_le_bytes(take(input,size_of::<Self>())?.try_into()?))}
        fn write(&self,out:&mut Vec<u8>){out.extend(self.to_le_bytes())}
    })*}
}
numbers!(u8, u16, u32, u64, i32, f64);
impl Wire for bool {
    fn read(i: &mut Input) -> Result<Self> {
        match u8::read(i)? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err("invalid cache boolean".into()),
        }
    }
    fn write(&self, o: &mut Vec<u8>) {
        o.push(u8::from(*self))
    }
}
impl Wire for String {
    fn read(i: &mut Input) -> Result<Self> {
        let n = u64::read(i)?;
        Ok(std::str::from_utf8(take(i, n.try_into()?)?)?.into())
    }
    fn write(&self, o: &mut Vec<u8>) {
        (self.len() as u64).write(o);
        o.extend(self.as_bytes())
    }
}
fn sequence<T>(i: &mut Input, n: u64, mut read: impl FnMut(&mut Input) -> Result<T>) -> Result<Vec<T>> {
    if n > 65535 || n > i.len() as u64 {
        return Err("invalid preset cache count".into());
    }
    // Never reserve based on an untrusted length.
    let mut items = Vec::new();
    for _ in 0..n {
        items.push(read(i)?)
    }
    Ok(items)
}
impl<T: Wire> Wire for Vec<T> {
    fn read(i: &mut Input) -> Result<Self> {
        let n = u64::read(i)?;
        sequence(i, n, T::read)
    }
    fn write(&self, o: &mut Vec<u8>) {
        (self.len() as u64).write(o);
        for x in self {
            x.write(o)
        }
    }
}
impl<const N: usize> Wire for [f64; N] {
    fn read(i: &mut Input) -> Result<Self> {
        let mut point = [0.; N];
        for x in &mut point {
            *x = f64::read(i)?
        }
        Ok(point)
    }
    fn write(&self, o: &mut Vec<u8>) {
        for x in self {
            x.write(o)
        }
    }
}
macro_rules! record {
    ($t:ident,$($field:ident),+)=>{impl Wire for $t {
        fn read(i:&mut Input)->Result<Self>{Ok(Self{$($field:Wire::read(i)?),+})}
        fn write(&self,o:&mut Vec<u8>){$(self.$field.write(o);)+}
    }}
}
record!(FloatOrPercent, value, percent);
record!(
    PrinterModel,
    name,
    model_id,
    sla,
    family,
    variants,
    default_materials,
    unsupported_beds,
    bed_model,
    bed_texture,
    image_bed_type,
    bottom_texture_end_name,
    use_double_extruder_default_texture,
    bottom_texture_rect,
    bottom_texture_rect_longer,
    middle_texture_rect,
    hotend_model
);

// ConfigOptionType uses bit 14 for vectors. Enum values have their own dictionary.
macro_rules! options {
    ($($tag:literal => $kind:ident),+)=> {
        fn type_id(v:&Value)->u16{match v {$(Value::$kind(_)=>$tag,)+Value::Enum(_)=>9,Value::Enums(_)=>0x4009}}
        fn read_value(i:&mut Input,tag:u16)->Result<Value>{Ok(match tag {$($tag=>Value::$kind(Wire::read(i)?),)+_=>return Err("unknown cache option type".into())})}
        fn write_value(o:&mut Vec<u8>,v:&Value){match v {$(Value::$kind(x)=>x.write(o),)+Value::Enum(_)|Value::Enums(_)=>unreachable!()}}
    }
}
options!(1=>Float,2=>Int,3=>String,4=>Percent,5=>FloatOrPercent,6=>Point,7=>Point3,8=>Bool,
    0x4001=>Floats,0x4002=>Ints,0x4003=>Strings,0x4004=>Percents,0x4005=>FloatsOrPercents,
    0x4006=>Points,0x4008=>Bools,0x400a=>PointsGroups,0x400b=>IntsGroups);

struct Dictionary {
    keys: Vec<String>,
    types: Vec<u16>,
    names: Vec<String>,
}
impl Dictionary {
    fn config(&self, i: &mut Input) -> Result<DynamicConfig> {
        let mut config = DynamicConfig::default();
        let mut ctx = SubstitutionContext::new(SubstitutionRule::EnableSilent);
        let n = u32::read(i)? as usize;
        if n > self.keys.len() {
            return Err("invalid option count".into());
        }
        for _ in 0..n {
            let idx = u16::read(i)? as usize;
            let key = self.keys.get(idx).ok_or("unknown cache key")?;
            let tag = self.types[idx];
            let def = PRINT_CONFIG.get(key);
            let value = if matches!(tag, 9 | 0x4009) {
                let count = u32::read(i)?;
                if tag == 9 && count != 1 {
                    return Err("invalid scalar enum".into());
                }
                let written = if tag == 9 { OptionType::Enum } else { OptionType::Enums };
                let retyped = def.is_some_and(|d| d.option_type != written);
                let mut text = String::new();
                let map = def.and_then(|d| d.enum_map);
                let mut usable = true;
                let values = sequence(i, count.into(), |i| {
                    let index = u16::read(i)? as usize;
                    if retyped {
                        if !text.is_empty() {
                            text.push(',');
                        }
                        if index == 0 {
                            let raw = i32::read(i)?;
                            if raw == i32::MAX { text.push_str("nil") } else { text.push_str(&raw.to_string()) }
                        } else {
                            text.push_str(self.names.get(index).ok_or("unknown enum index")?);
                        }
                        if text.len() > 1024 * 1024 {
                            return Err("oversized retyped enum".into());
                        }
                        return Ok(0);
                    }
                    if index == 0 {
                        return i32::read(i);
                    }
                    let name = self.names.get(index).ok_or("unknown enum index")?;
                    Ok(map.and_then(|m| m.value(name)).unwrap_or_else(|| {
                        usable = false;
                        0
                    }))
                })?;
                if retyped {
                    let _ = config.set_deserialize(key, &text, &mut ctx);
                    continue;
                }
                if !usable {
                    continue;
                }
                if tag == 9 { Value::Enum(values[0]) } else { Value::Enums(values) }
            } else {
                read_value(i, tag)?
            };
            let Some(def) = def else { continue };
            let option = ConfigOption { value, nullable: def.nullable, enum_map: def.enum_map };
            if option.option_type() == def.option_type {
                config.insert(key, option)
            } else if let Ok(text) = option.serialize() {
                let _ = config.set_deserialize(key, &text, &mut ctx);
            }
        }
        Ok(config)
    }
    fn entry(&self, i: &mut Input) -> Result<Entry> {
        Ok(Entry {
            name: Wire::read(i)?,
            path: Wire::read(i)?,
            src: self.config(i)?,
            inherits: Wire::read(i)?,
            includes: Wire::read(i)?,
            description: Wire::read(i)?,
            instantiation: Wire::read(i)?,
            setting_id: Wire::read(i)?,
            filament_id: Wire::read(i)?,
            renamed_from: Wire::read(i)?,
        })
    }
}
fn version(s: &str) -> Result<[u32; 4]> {
    let v = profile_version(s).ok_or("invalid vendor version")?;
    let mut parts = [0; 4];
    for (p, x) in parts.iter_mut().zip(v.split('.')) {
        *p = x.parse()?
    }
    Ok(parts)
}

pub(super) fn load(path: &Path, id: &str, manifest: &Path) -> Result<Vendor> {
    let mut bytes = Vec::new();
    fs::File::open(path)?.take(MAX_BODY + 21).read_to_end(&mut bytes)?;
    let expected = if manifest.try_exists()? { Some(version(field(&read(manifest)?, "version"))?) } else { None };
    decode(&bytes, id, expected)
}
fn stamp<'a>(input: &mut Input<'a>) -> Result<&'a str> {
    let n = u64::read(input)?;
    if n == 0 || n > 1024 {
        return Err("invalid preset cache stamp".into());
    }
    Ok(std::str::from_utf8(take(input, n as usize)?)?)
}
/// Checks that the cache is whole and returns the version it was made for.
fn header<'a>(i: &mut Input<'a>, id: &str) -> Result<&'a str> {
    if u32::read(i)? != MAGIC || u32::read(i)? != VERSION {
        return Err("invalid preset cache header".into());
    }
    let size = u64::read(i)?;
    let crc = u32::read(i)?;
    if size > MAX_BODY || size != i.len() as u64 || crc32fast::hash(i) != crc {
        return Err("damaged preset cache".into());
    }
    if u32::read(i)? != VERSION || stamp(i)? != id {
        return Err("wrong preset cache".into());
    }
    stamp(i)
}
/// `installed_vendor_version` and `resource_vendor_version`: the version of the form that would be
/// loaded, which is the cache unless the profile beside it is newer.
pub fn vendor_version(root: &Path, id: &str) -> Option<[u32; 3]> {
    // The original packs the last two numbers into one.
    let packed = |[major, minor, high, low]: [u32; 4]| [major, minor, high.saturating_mul(100).saturating_add(low)];
    let profile = read(&root.join(format!("{id}.json"))).ok();
    let profile = profile.and_then(|index| version(field(&index, "version")).ok()).map(packed);
    let cache = fs::read(root.join(format!("{id}.opc"))).ok();
    let cache = cache.and_then(|bytes| version(header(&mut bytes.as_slice(), id).ok()?).ok()).map(packed);
    cache.max(profile)
}
fn decode(mut i: Input, id: &str, expected: Option<[u32; 4]>) -> Result<Vendor> {
    let i = &mut i;
    let stamp = header(i, id)?;
    if expected.is_some_and(|v| !version(stamp).is_ok_and(|s| s >= v)) {
        return Err("stale preset cache".into());
    }
    let dict = Dictionary { keys: Wire::read(i)?, types: Wire::read(i)?, names: Wire::read(i)? };
    if dict.keys.len() != dict.types.len() || dict.names.first().is_none_or(|s| !s.is_empty()) {
        return Err("invalid cache dictionary".into());
    }
    if u64::read(i)? != 1 || String::read(i)? != id {
        return Err("cache missing vendor".into());
    }
    let name = String::read(i)?;
    if String::read(i)? != id {
        return Err("invalid vendor id".into());
    }
    let vendor = VendorProfile {
        name,
        version: profile_version(&String::read(i)?).ok_or("invalid cache version")?,
        config_update_url: Wire::read(i)?,
        models: BTreeMap::new(),
        order: vec![],
    };
    let _changelog = String::read(i)?;
    let count = u64::read(i)?;
    let models = sequence(i, count, |i| Ok((String::read(i)?, PrinterModel::read(i)?)))?;
    let _filaments = Vec::<String>::read(i)?;
    let _materials = Vec::<String>::read(i)?;
    let entries = Default::default();
    let mut data = Vendor { vendor, models, entries, errors: 0 };
    for group in &mut data.entries {
        let n = u32::read(i)?;
        *group = sequence(i, n.into(), |i| dict.entry(i))?;
    }
    data.errors = u64::read(i)?;
    if !i.is_empty() {
        return Err("trailing preset cache data".into());
    }
    Ok(data)
}

fn intern(table: &mut Vec<String>, indices: &mut BTreeMap<String, u16>, key: &str) -> Result<u16> {
    if let Some(&index) = indices.get(key) {
        return Ok(index);
    }
    if table.len() >= 65535 {
        return Err("preset cache dictionary full".into());
    }
    let index = table.len() as u16;
    indices.insert(key.into(), index);
    table.push(key.into());
    Ok(index)
}

fn encode(id: &str, data: &Vendor) -> Result<Vec<u8>> {
    let mut keys = Vec::new();
    let mut types = Vec::new();
    let mut names = vec![String::new()];
    let mut key_indices = BTreeMap::new();
    let mut enum_indices = BTreeMap::new();
    // Build the dictionary in first-use order while writing its references.
    let mut entries = Vec::new();
    for group in &data.entries {
        (group.len() as u32).write(&mut entries);
        for e in group {
            e.name.write(&mut entries);
            e.path.write(&mut entries);
            (e.src.keys().count() as u32).write(&mut entries);
            for (key, opt) in e.src.iter() {
                let index = intern(&mut keys, &mut key_indices, key)?;
                if index as usize == types.len() {
                    types.push(type_id(&opt.value))
                }
                index.write(&mut entries);
                let values = match &opt.value {
                    Value::Enum(x) => std::slice::from_ref(x),
                    Value::Enums(xs) => xs.as_slice(),
                    other => {
                        write_value(&mut entries, other);
                        continue;
                    }
                };
                (values.len() as u32).write(&mut entries);
                for &value in values {
                    if let Some(name) = opt.enum_map.and_then(|m| m.name(value)).filter(|n| !n.is_empty()) {
                        intern(&mut names, &mut enum_indices, name)?.write(&mut entries)
                    } else {
                        0u16.write(&mut entries);
                        value.write(&mut entries)
                    }
                }
            }
            e.inherits.write(&mut entries);
            e.includes.write(&mut entries);
            e.description.write(&mut entries);
            e.instantiation.write(&mut entries);
            e.setting_id.write(&mut entries);
            e.filament_id.write(&mut entries);
            e.renamed_from.write(&mut entries);
        }
    }
    let v = &data.vendor;
    let id = id.to_owned();
    let mut out = vec![0; 20];
    VERSION.write(&mut out);
    id.write(&mut out);
    v.version.write(&mut out);
    keys.write(&mut out);
    types.write(&mut out);
    names.write(&mut out);
    1u64.write(&mut out);
    id.write(&mut out);
    v.name.write(&mut out);
    id.write(&mut out);
    let [a, b, c, d] = version(&v.version)?;
    format!("{a}.{b}.{}", u64::from(c) * 100 + u64::from(d)).write(&mut out);
    v.config_update_url.write(&mut out);
    String::new().write(&mut out); // changelog
    (data.models.len() as u64).write(&mut out);
    for (key, model) in &data.models {
        key.write(&mut out);
        model.write(&mut out)
    }
    0u64.write(&mut out); // default filaments
    0u64.write(&mut out); // default SLA materials
    out.append(&mut entries);
    data.errors.write(&mut out);
    let size = (out.len() - 20) as u64;
    if size > MAX_BODY {
        return Err("vendor cache too large".into());
    }
    let crc = crc32fast::hash(&out[20..]);
    out[..4].copy_from_slice(&MAGIC.to_le_bytes());
    out[4..8].copy_from_slice(&VERSION.to_le_bytes());
    out[8..16].copy_from_slice(&size.to_le_bytes());
    out[16..20].copy_from_slice(&crc.to_le_bytes());
    Ok(out)
}

impl PresetBundle {
    /// Generate a vendor cache from source JSON. Ordinary loads never rewrite resources.
    pub fn generate_vendor_cache(root: &Path, id: &str, output: &Path) -> Result<()> {
        if !valid_name(id) {
            return Err("invalid vendor name".into());
        }
        let mut ctx = SubstitutionContext::new(SubstitutionRule::Enable);
        let data = Self::parse_vendor(root, id, &mut ctx)?;
        let bytes = encode(id, &data)?;
        collection::write_atomic(&output.join(format!("{id}.opc")), &bytes)
    }
}

/// Parse the complete cache before installing it as a vendor profile.
pub fn validate_vendor_cache(path: &Path, vendor: &str) -> Result<String> {
    let mut bytes = Vec::new();
    fs::File::open(path)?.take(MAX_BODY + 21).read_to_end(&mut bytes)?;
    Ok(decode(&bytes, vendor, None)?.vendor.version)
}

#[test]
fn cache_selection_and_damage() -> Result<()> {
    let root = std::env::temp_dir().join(format!("opc-{}", Uuid::new_v4()));
    fs::create_dir_all(root.join("Demo"))?;
    let manifest = root.join("Demo.json");
    let profile = root.join("Demo/process.json");
    let cache = root.join("Demo.opc");
    let index = |version: &str| {
        fs::write(&manifest,serde_json::json!({"name":"Demo","version":version,"process_list":[{"name":"Test","sub_path":"process.json"}]}).to_string())
    };
    let preset = |walls: &str| {
        fs::write(&profile, serde_json::json!({"name":"Test","instantiation":"true","wall_loops":walls}).to_string())
    };
    let walls = || -> Result<Option<i32>> {
        let b = PresetBundle::load_system(&root, &mut SubstitutionContext::new(SubstitutionRule::Enable))?;
        assert!(b.warnings.is_empty() && b.failed_vendors.is_empty());
        Ok(b.prints.presets["Test"].config.int("wall_loops"))
    };
    index("2.5.0.9")?;
    preset("3")?;
    assert_eq!(walls()?, Some(3));
    PresetBundle::generate_vendor_cache(&root, "Demo", &root)?;
    let bytes = fs::read(&cache)?;
    preset("5")?;
    assert_eq!(walls()?, Some(3));
    index("2.5.0.10")?;
    assert_eq!(walls()?, Some(5));
    assert_eq!(vendor_version(&root, "Demo"), Some([2, 5, 10]));
    index("2.5.0.8")?;
    assert_eq!(walls()?, Some(3));
    assert_eq!(vendor_version(&root, "Demo"), Some([2, 5, 9]));
    fs::write(&cache, &bytes[..bytes.len() - 1])?;
    assert_eq!(walls()?, Some(5));
    assert_eq!(vendor_version(&root, "Demo"), Some([2, 5, 8]));
    fs::remove_file(manifest)?;
    fs::write(cache, &bytes)?;
    assert_eq!(walls()?, Some(3));
    fs::remove_dir_all(root)?;
    assert!(decode(&bytes, "Other", None).is_err());
    for n in 0..bytes.len() {
        assert!(decode(&bytes[..n], "Demo", None).is_err())
    }
    let mut state = 7431u64;
    for _ in 0..10000 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        let mut bad = bytes.clone();
        bad[(state >> 8) as usize % bytes.len()] ^= 1 << (state % 8);
        assert!(decode(&bad, "Demo", None).is_err());
    }
    // Forge a matching checksum over impossible cereal lengths.
    for offset in [24, 36, 51] {
        let mut bad = bytes.clone();
        bad[offset..offset + 8].fill(255);
        let crc = crc32fast::hash(&bad[20..]);
        bad[16..20].copy_from_slice(&crc.to_le_bytes());
        assert!(decode(&bad, "Demo", None).is_err());
    }
    Ok(())
}
