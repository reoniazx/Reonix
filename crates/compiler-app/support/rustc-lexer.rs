#![feature(rustc_private)]
extern crate rustc_driver;
extern crate rustc_lexer;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let source = std::fs::read_to_string(std::env::args().nth(1).ok_or("missing source")?)?;
    let mut offset = 0;
    for token in rustc_lexer::tokenize(&source, rustc_lexer::FrontmatterAllowed::No) {
        let end = offset + token.len as usize;
        println!("{offset}\t{end}\t{:?}", token.kind);
        offset = end;
    }
    Ok(())
}
