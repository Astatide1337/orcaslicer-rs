"""Compare RGBA results with the pinned colorpicker-model.js, without launching a webview."""
from pathlib import Path
import subprocess
import tempfile

web = Path.home() / '.local/share/orcaslicer-rs/reference/resources/web/dialog/ColorPickerDialog'
js = """
const m=require(process.argv[1]);
for(let r=0;r<256;++r)for(let g=0;g<256;g+=7) {
    const c=[r,g,(r*173+g*51)%256,(r+g)%256];
    console.log(m.toHex(m.contrastColor(c,m.NEW_GRADIENT_HUE_SHIFT)),m.toHex([...m.hslToRgb(...m.rgbToHsl(...c)),c[3]]));
}
"""
rust = Path('crates/gui/src/colour/channels.rs').read_text()+"""
fn main(){
    for r in 0..256u32 { for g in (0..256u32).step_by(7) {
        let c=[r as u8,g as u8,(r*173+g*51) as u8,(r+g) as u8];
        assert_eq!(parse(&hex(c,true)),Some(c));
        println!("{} {}",hex(contrast(c),false),hex(rgb(hsl(c),c[3]),false));
    }}
}
"""
with tempfile.TemporaryDirectory() as tmp:
    src = Path(tmp) / 'colors.rs'
    src.write_text(rust)
    exe = src.with_suffix('')
    subprocess.run(['rustc','--edition=2024', src, '-o', exe], check=True)
    expected = subprocess.check_output(['node','-e',js, web / 'colorpicker-model.js']).splitlines()
    result = subprocess.check_output([exe]).splitlines()
    for i,(a,b) in enumerate(zip(expected,result,strict=True)):
        if a != b:
            raise SystemExit(f'Color {i}: {a} differs from {b}')
    print(len(expected), 'gradient additions, hex and HSL conversions matched')

palette_js = """
global.window = {};
require(process.argv[1]);
Object.values(window.ColorPickerPalettes).forEach((entries,group) => {
    for (const entry of entries) console.log(group+'\\t'+entry.name+'\\t'+(entry.hex||entry.grad).toUpperCase());
});
"""
source = Path('crates/gui/src/colour.rs').read_text()
palette_rs = Path('crates/gui/src/colour/channels.rs').read_text() + """
use std::path::Path;
""" + source[source.index('type Swatch'):source.index('fn legacy(')] + source[source.index('struct Entry'):source.index('fn swatch(')] + """
fn main(){
    for entry in palette(Path::new(&std::env::args().nth(1).unwrap())) {
        let colors = entry.colors.into_iter().map(|v|hex(v,true)).collect::<Vec<_>>();
        println!("{}\\t{}\\t{}",entry.group,entry.name,colors.join("-"));
    }
}
"""
with tempfile.TemporaryDirectory() as tmp:
    src = Path(tmp) / 'palette.rs'
    src.write_text(palette_rs)
    exe = src.with_suffix('')
    subprocess.run(['rustc','--edition=2024',src,'-o',exe],check=True)
    expected = subprocess.check_output(['node','-e',palette_js,web/'palettes.js']).splitlines()
    result = subprocess.check_output([exe,web.parents[2]]).splitlines()
    for n,(a,b) in enumerate(zip(expected,result,strict=True)):
        if a!=b:
            raise SystemExit(f'Palette row {n}: {a} differs from {b}')
    print(len(expected),'palette names and ordered colors matched')
