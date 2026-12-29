use std::{
    io::{self, Read, Write},
    path::Path,
};
fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args().collect();
    let language = orca_i18n::Language::load(Path::new(&args[1]), &args[2]).unwrap();
    assert_eq!(language.code, args[2]);
    let mut data = String::new();
    io::stdin().read_to_string(&mut data)?;
    let mut out = io::BufWriter::new(io::stdout().lock());
    for fields in data.split_terminator('\0').collect::<Vec<_>>().chunks(4) {
        let &[context, id, plural, count] = fields else { panic!("short input") };
        let text = if !context.is_empty() {
            language.context(context, id)
        } else if plural.is_empty() {
            language.tr(id)
        } else {
            language.plural(id, plural, count.parse().unwrap())
        };
        write!(out, "{text}\0")?;
    }
    out.flush()
}
