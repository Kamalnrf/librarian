//! `librarian`: the relay, the command line and the stdio MCP server in one binary.

use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use clap::{Parser, Subcommand};
use rmcp::ServiceExt;

use librarian::{
    client::{Client, encode, walk},
    mcp::{Backend, Tools},
    ops::{Op, bytes},
};

#[derive(Parser)]
#[command(name = "librarian", version, about = "A file store on your own machine that you and your agents share")]
struct Cli {
    /// Folder that holds the library [default: ~/.librarian]
    #[arg(long, env = "LIBRARIAN_DATA", global = true)]
    data: Option<PathBuf>,
    /// Address of the relay
    #[arg(long, env = "LIBRARIAN_URL", global = true, default_value = "http://127.0.0.1:7777")]
    url: String,
    /// Record changes under this agent's name instead of yours
    #[arg(long, env = "LIBRARIAN_AGENT", global = true)]
    agent: Option<String>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the relay
    Serve {
        #[arg(long, default_value_t = 7777)]
        port: u16,
        /// A host name whose requests come through a proxy that has already signed you in
        #[arg(long)]
        trust_host: Option<String>,
        /// The name your own changes are recorded under [default: your user name]
        #[arg(long)]
        owner: Option<String>,
    },
    #[command(flatten)]
    Op(Op),
    /// Add files or folders of any size
    Put {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Folder in the library to add them to
        #[arg(long, default_value = "/")]
        to: String,
    },
    /// Fetch a file's bytes
    Get {
        path: String,
        /// Where to save it, or "-" for standard output [default: its name, in this folder]
        #[arg(long)]
        out: Option<PathBuf>,
        /// An earlier version number from `history`
        #[arg(long)]
        version: Option<i64>,
    },
    /// Serve the operations to an agent over stdio (MCP)
    Mcp,
    /// Say whether the relay is running and what it holds
    Status,
    /// Print the address that opens the library in a browser on this machine
    Open,
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Runtime::new().map_err(|e| e.to_string())
}

fn run(cli: Cli) -> Result<(), String> {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    let data = cli.data.unwrap_or_else(|| Path::new(&home).join(".librarian"));
    let client = || Client::new(&cli.url, &data, cli.agent.clone());

    match cli.command {
        Command::Serve { port, trust_host, owner } => {
            let app = librarian::relay(&data, port, trust_host, owner)?;
            eprintln!("Librarian is serving {} at http://127.0.0.1:{port}", data.display());
            librarian::serve(app)
        }
        Command::Op(mut op) => {
            if let Op::Write(args) = &mut op {
                if args.content == "-" {
                    args.content.clear();
                    std::io::stdin().read_to_string(&mut args.content).map_err(|e| format!("Could not read standard input: {e}"))?;
                }
            }
            print!("{}", client()?.op(&op)?);
            Ok(())
        }
        Command::Put { files, to } => {
            let client = client()?;
            let mut found = vec![];
            for file in &files {
                let name = file.canonicalize().ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
                let name = name.ok_or_else(|| format!("{} is not a file or folder", file.display()))?;
                walk(file, name, &mut found).map_err(|e| format!("{}: {e}", file.display()))?;
            }
            for (file, relative) in found {
                let done = client.put(&file, &format!("{}/{relative}", to.trim_end_matches('/')))?;
                let path = done["path"].as_str().unwrap_or_default();
                let size = bytes(done["size"].as_u64().unwrap_or(0));
                if done["changed"] == false {
                    println!("{path} is already there with these contents ({size})");
                } else {
                    let kind = if done["created"] == true { "Added" } else { "Updated" };
                    println!("{kind} {path} ({size}), version {}; sent {} of {} blocks", done["version"], done["sent"], done["blocks"]);
                }
            }
            Ok(())
        }
        Command::Get { path, out, version } => {
            let client = client()?;
            let it = client.get(&format!("/api/resolve?path={}", encode(&path)))?;
            let name = it["name"].as_str().unwrap_or("file");
            if it["kind"] == "folder" {
                return Err(format!("{path} is a folder. Name one file in it."));
            }
            let id = it["id"].as_i64().unwrap_or(0);
            if out.as_deref() == Some(Path::new("-")) {
                client.download(id, version, &mut std::io::stdout().lock())?;
                return Ok(());
            }
            let target = out.unwrap_or_else(|| PathBuf::from(name));
            let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&target).map_err(|e| match e.kind() {
                std::io::ErrorKind::AlreadyExists => format!("{} already exists. Pass --out to save under another name.", target.display()),
                _ => format!("{}: {e}", target.display()),
            })?;
            match client.download(id, version, &mut file).and_then(|n| file.flush().map(|_| n).map_err(|e| e.to_string())) {
                Ok(n) => {
                    eprintln!("Saved {path} to {} ({})", target.display(), bytes(n));
                    Ok(())
                }
                Err(e) => {
                    let _ = std::fs::remove_file(&target);
                    Err(e)
                }
            }
        }
        Command::Mcp => {
            let tools = Tools::new(Backend::Relay(client()?));
            runtime()?.block_on(async {
                let serving = tools.serve(rmcp::transport::stdio()).await.map_err(|e| e.to_string())?;
                serving.waiting().await.map_err(|e| e.to_string())?;
                Ok(())
            })
        }
        Command::Status => {
            let client = client()?;
            let s = client.get("/api/status")?;
            println!("Librarian {} is running at {}", s["version"].as_str().unwrap_or("?"), client.base);
            println!("Library: {} files, {}, in {}", s["files"], bytes(s["bytes"].as_u64().unwrap_or(0)), s["data"].as_str().unwrap_or("?"));
            println!("Owner: {}", s["owner"].as_str().unwrap_or("?"));
            Ok(())
        }
        Command::Open => {
            let client = client()?;
            client.get("/api/status")?;
            println!("{}", client.open_url());
            Ok(())
        }
    }
}
