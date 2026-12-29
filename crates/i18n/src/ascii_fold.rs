//! Fold accents and compatibility characters as in slic3r/Utils/ASCIIFolding.cpp.

use crate::ascii_table::ASCII_FOLD;

/// Returns the ASCII replacement for one folded character, if it has one.
pub fn ascii_replacement(character: char) -> Option<&'static str> {
    ASCII_FOLD.binary_search_by_key(&u32::from(character), |&(code, _)| code).ok().map(|index| ASCII_FOLD[index].1)
}

/// Fold legacy export names and search strings. Characters outside the folding
/// table are preserved, including combining marks and non-Latin scripts.
pub fn fold_utf8_to_ascii(value: &str, for_filename: bool) -> String {
    let mut folded = String::with_capacity(value.len());
    for character in value.chars() {
        if let Some(replacement) = ascii_replacement(character) {
            folded.push_str(replacement);
        } else {
            folded.push(character);
        }
    }
    if for_filename && let Some(index) = folded.rfind(['/', '\\']) {
        let filename = folded.split_off(index + 1);
        folded.pop();
        folded.push('\\');
        folded.extend(
            filename
                .chars()
                .filter(|character| !matches!(character, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0')),
        );
    }
    folded
}
