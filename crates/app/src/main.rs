#![forbid(unsafe_code)]
#![cfg_attr(
    test,
    allow(
        clippy::disallowed_macros,
        clippy::disallowed_methods,
        clippy::panic_in_result_fn,
        reason = "a failing test is supposed to panic"
    )
)]

mod peripherals;
mod shell;
mod ui;

use anyhow::{Result, bail};

const HELP: &str = "\
viralata - configure peripherals that only have Windows software

  viralata                   open the window
  viralata udev-rule FAMILY  print the udev rule that grants access
  viralata --version         print the version
";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        [] => shell::run(),
        ["udev-rule", id] => match peripherals::find(id) {
            Some(family) => print!("{}", family.udev_rule),
            None => {
                let known: Vec<_> = peripherals::FAMILIES.iter().map(|f| f.id).collect();
                bail!("unknown family {id}; known: {}", known.join(", "));
            }
        },
        ["--version" | "-V"] => println!("viralata {}", env!("CARGO_PKG_VERSION")),
        ["help" | "--help" | "-h"] => print!("{HELP}"),
        _ => bail!("unknown arguments\n\n{HELP}"),
    }
    Ok(())
}
