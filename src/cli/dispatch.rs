use std::path::Path;

use crate::support::cfg::loader;
use crate::support::error::AppResult;
use crate::support::log::format::{lg, ly};

pub async fn execute(root: &Path) -> AppResult<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = match args.first() {
        Some(value) => value.as_str(),
        None => {
            ly("The bot needs a command before it starts");
            ly("Use create enroll run probe or check instead");
            return Ok(());
        }
    };

    match command {
        "create" | "enroll" => {
            let count = crate::cli::create::target_from(args.get(1))?;
            let setup = loader::load(root)?;
            crate::cli::create::run(&setup, count).await
        }
        "run" => {
            let setup = loader::load(root)?;
            crate::job::run_loop::run(&setup).await
        }
        "probe" => {
            let setup = loader::load(root)?;
            crate::cli::probe::run(&setup).await
        }
        "selftest" => crate::cli::selftest::run(root),
        "check" => {
            let setup = loader::load(root)?;
            ly(&format!(
                "The setup holds {} keys and {} proxies",
                setup.keys.len(),
                setup.proxies.len()
            ));
            lg("The configuration and every input file were read");
            Ok(())
        }
        other => {
            ly(&format!("The command {} is not known here", other));
            ly("Use create enroll run probe or check instead");
            Ok(())
        }
    }
}
