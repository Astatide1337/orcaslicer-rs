//! JSON as nlohmann writes it, with its Grisu2. The shortest decimal is not unique,
//! notably for float mesh coordinates widened to double.
use serde::Serialize;
use serde_json::ser::{CompactFormatter, Formatter, PrettyFormatter};
use std::fmt::Write;
use std::io;

// Nearest 64-bit significand and binary exponent of 10^(-300 + 8*i).
const POWERS: [(u64, i32); 79] = [
    (0xab70fe17c79ac6ca, -1060),
    (0xff77b1fcbebcdc4f, -1034),
    (0xbe5691ef416bd60c, -1007),
    (0x8dd01fad907ffc3c, -980),
    (0xd3515c2831559a83, -954),
    (0x9d71ac8fada6c9b5, -927),
    (0xea9c227723ee8bcb, -901),
    (0xaecc49914078536d, -874),
    (0x823c12795db6ce57, -847),
    (0xc21094364dfb5637, -821),
    (0x9096ea6f3848984f, -794),
    (0xd77485cb25823ac7, -768),
    (0xa086cfcd97bf97f4, -741),
    (0xef340a98172aace5, -715),
    (0xb23867fb2a35b28e, -688),
    (0x84c8d4dfd2c63f3b, -661),
    (0xc5dd44271ad3cdba, -635),
    (0x936b9fcebb25c996, -608),
    (0xdbac6c247d62a584, -582),
    (0xa3ab66580d5fdaf6, -555),
    (0xf3e2f893dec3f126, -529),
    (0xb5b5ada8aaff80b8, -502),
    (0x87625f056c7c4a8b, -475),
    (0xc9bcff6034c13053, -449),
    (0x964e858c91ba2655, -422),
    (0xdff9772470297ebd, -396),
    (0xa6dfbd9fb8e5b88f, -369),
    (0xf8a95fcf88747d94, -343),
    (0xb94470938fa89bcf, -316),
    (0x8a08f0f8bf0f156b, -289),
    (0xcdb02555653131b6, -263),
    (0x993fe2c6d07b7fac, -236),
    (0xe45c10c42a2b3b06, -210),
    (0xaa242499697392d3, -183),
    (0xfd87b5f28300ca0e, -157),
    (0xbce5086492111aeb, -130),
    (0x8cbccc096f5088cc, -103),
    (0xd1b71758e219652c, -77),
    (0x9c40000000000000, -50),
    (0xe8d4a51000000000, -24),
    (0xad78ebc5ac620000, 3),
    (0x813f3978f8940984, 30),
    (0xc097ce7bc90715b3, 56),
    (0x8f7e32ce7bea5c70, 83),
    (0xd5d238a4abe98068, 109),
    (0x9f4f2726179a2245, 136),
    (0xed63a231d4c4fb27, 162),
    (0xb0de65388cc8ada8, 189),
    (0x83c7088e1aab65db, 216),
    (0xc45d1df942711d9a, 242),
    (0x924d692ca61be758, 269),
    (0xda01ee641a708dea, 295),
    (0xa26da3999aef774a, 322),
    (0xf209787bb47d6b85, 348),
    (0xb454e4a179dd1877, 375),
    (0x865b86925b9bc5c2, 402),
    (0xc83553c5c8965d3d, 428),
    (0x952ab45cfa97a0b3, 455),
    (0xde469fbd99a05fe3, 481),
    (0xa59bc234db398c25, 508),
    (0xf6c69a72a3989f5c, 534),
    (0xb7dcbf5354e9bece, 561),
    (0x88fcf317f22241e2, 588),
    (0xcc20ce9bd35c78a5, 614),
    (0x98165af37b2153df, 641),
    (0xe2a0b5dc971f303a, 667),
    (0xa8d9d1535ce3b396, 694),
    (0xfb9b7cd9a4a7443c, 720),
    (0xbb764c4ca7a44410, 747),
    (0x8bab8eefb6409c1a, 774),
    (0xd01fef10a657842c, 800),
    (0x9b10a4e5e9913129, 827),
    (0xe7109bfba19c0c9d, 853),
    (0xac2820d9623bf429, 880),
    (0x80444b5e7aa7cf85, 907),
    (0xbf21e44003acdd2d, 933),
    (0x8e679c2f5e44ff8f, 960),
    (0xd433179d9c8cb841, 986),
    (0x9e19db92b4e31ba9, 1013),
];

// Scale the rounding interval into a fixed point range. Emit the
// shortest prefix of the upper bound still within that interval.
fn decimal(v: f64) -> (u64, i32) {
    let bits = v.to_bits();
    let exp = (bits >> 52) as i32;
    let mantissa = bits & ((1 << 52) - 1);
    let f = if exp == 0 { mantissa } else { mantissa + (1 << 52) };
    let shift = f.leading_zeros();
    let e = exp.max(1) - 1075 - shift as i32;
    let h = -61 - e;
    let k = h * 78913 / (1 << 18) + i32::from(h > 0);
    let index = (307 + k) / 8;
    let (power, binary) = POWERS[index as usize];
    let mul = |x: u64| ((u128::from(x) * u128::from(power) + (1 << 63)) >> 64) as u64;
    let mid = f << shift;
    let half = 1 << (shift - 1);
    let lower = mul(mid - if exp > 1 && mantissa == 0 { half / 2 } else { half }) + 1;
    let upper = mul(mid + half) - 1;
    let mut width = upper - lower;
    let mut distance = upper - mul(mid);
    let one = 1u64 << (-(binary + e + 64));
    let mut exponent = 300 - 8 * index;
    let mut digits = upper / one;
    let mut rest = upper % one;
    let mut step = one;
    if rest <= width {
        while digits >= 10 && upper % (step * 10) <= width {
            step *= 10;
            digits /= 10;
            exponent += 1;
        }
        rest = upper % step;
    } else {
        while rest > width {
            rest *= 10;
            digits = digits * 10 + rest / one;
            rest %= one;
            width *= 10;
            distance *= 10;
            exponent -= 1;
        }
    }
    while rest < distance && width - rest >= step && distance - rest > step / 2 {
        digits -= 1;
        rest += step;
    }
    (digits, exponent)
}

fn number(out: &mut String, v: f64) {
    if v.is_sign_negative() {
        out.push('-');
    }
    if v == 0. {
        out.push_str("0.0");
        return;
    }
    let (digits, e) = decimal(v.abs());
    let digits = digits.to_string();
    let pos = digits.len() as i32 + e;
    match pos {
        1..=15 if e >= 0 => {
            out.push_str(&digits);
            out.extend(std::iter::repeat_n('0', e as usize));
            out.push_str(".0");
        }
        1..=15 => {
            let (a, b) = digits.split_at(pos as usize);
            write!(out, "{a}.{b}").unwrap();
        }
        -3..=0 => {
            out.push_str("0.");
            out.extend(std::iter::repeat_n('0', (-pos) as usize));
            out.push_str(&digits);
        }
        _ => {
            out.push_str(&digits[..1]);
            if digits.len() > 1 {
                out.push('.');
                out.push_str(&digits[1..]);
            }
            write!(out, "e{:+03}", pos - 1).unwrap();
        }
    }
}

/// Writes numbers in its own way and leaves everything else to another formatter.
struct Numbers<F>(F);
macro_rules! same {
    ($($name:ident($($arg:ident: $kind:ty),*);)*) => {
        $(fn $name<W: ?Sized + io::Write>(&mut self, out: &mut W $(, $arg: $kind)*) -> io::Result<()> {
            self.0.$name(out $(, $arg)*)
        })*
    };
}
impl<F: Formatter> Formatter for Numbers<F> {
    fn write_f64<W: ?Sized + io::Write>(&mut self, out: &mut W, value: f64) -> io::Result<()> {
        let mut text = String::new();
        number(&mut text, value);
        out.write_all(text.as_bytes())
    }
    fn write_f32<W: ?Sized + io::Write>(&mut self, out: &mut W, value: f32) -> io::Result<()> {
        self.write_f64(out, value.into())
    }
    same! {
        begin_array();
        end_array();
        begin_array_value(first: bool);
        end_array_value();
        begin_object();
        end_object();
        begin_object_key(first: bool);
        end_object_key();
        begin_object_value();
        end_object_value();
    }
}

fn write(value: &impl Serialize, format: impl Formatter) -> String {
    let mut out = vec![];
    let mut serializer = serde_json::Serializer::with_formatter(&mut out, Numbers(format));
    value.serialize(&mut serializer).expect("writing JSON to memory cannot fail");
    String::from_utf8(out).expect("serde_json writes UTF-8")
}
pub fn to_string(value: &impl Serialize) -> String {
    write(value, CompactFormatter)
}
pub fn to_string_pretty(value: &impl Serialize, indent: &str) -> String {
    write(value, PrettyFormatter::with_indent(indent.as_bytes()))
}
