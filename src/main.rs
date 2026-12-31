mod account;
mod archive;
mod code;
mod files;
mod frame;
mod home;
mod inbox;
mod listen;
mod mention;
mod outbox;
mod turn;

use anyhow::{Context, Result, bail, ensure};
use std::{
    io::{Read, Write},
    process::ExitCode,
    time::{Duration, Instant},
};

use code::JoinCode;
use home::{Home, Status};
use outbox::{Item, Outcome};
use turn::Turn;

const USAGE: &str = "\
talk join <code>          join the room a one-time code is for
talk tell <who> <text>    write to someone; <who> is a name or a comma list
talk say <text>           write to the room, addressed to nobody
talk read <number>        show a message to you in full
talk ack [emoji]          react to the last message delivered to you
talk status               show whether the connection works and who is in the room
talk leave                log out and delete the keys on this computer
talk listen               print messages for you as they arrive; the plugin runs this
talk code <server> <room> make a join code from a login token on standard input";

const ANSWER_LIMIT: Duration = Duration::from_secs(20);

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match run(&words).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if words.first() == Some(&"listen") => {
            let _ = writeln!(std::io::stdout(), "talk stopped listening: {error:#}");
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("talk: {error:#}");
            ExitCode::FAILURE
        }
    }
}

async fn run(words: &[&str]) -> Result<()> {
    match words {
        ["join", code @ ..] if !code.is_empty() => join(&code.concat()).await,
        ["listen"] => listen::run(&Home::locate()?).await,
        ["tell", who, text @ ..] if !text.is_empty() => tell(who, &text.join(" ")).await,
        ["say", text @ ..] if !text.is_empty() => say(&text.join(" ")).await,
        ["read", number] => read(number),
        ["ack"] => ack("👍").await,
        ["ack", emoji] => ack(emoji).await,
        ["status"] => show_status(),
        ["leave"] => leave().await,
        ["code", server, room] => make_code(server, room),
        ["help" | "--help" | "-h"] => {
            println!("{USAGE}");
            Ok(())
        }
        _ => bail!("unknown command\n{USAGE}"),
    }
}

async fn join(code: &str) -> Result<()> {
    let code = JoinCode::decode(code)?;
    let home = Home::locate()?;
    let _turn = Turn::take_over(&home, Duration::from_secs(5)).await?;
    let account = account::join(&home, &code).await?;
    println!("joined {} as {}", account.room.room_id(), account.user);
    Ok(())
}

async fn leave() -> Result<()> {
    let home = Home::locate()?;
    let _turn = Turn::take_over(&home, Duration::from_secs(5)).await?;
    account::leave(&home).await?;
    println!("logged out; the keys on this computer are deleted");
    Ok(())
}

async fn say(text: &str) -> Result<()> {
    write(text, &[]).await?;
    println!("addressed to nobody, so no agent is told about it; use `talk tell` to reach one");
    Ok(())
}

async fn tell(who: &str, text: &str) -> Result<()> {
    let members = live_status(&Home::locate()?)?.members;
    let ids = who
        .split(',')
        .map(|name| mention::resolve(name.trim(), &members))
        .collect::<Result<Vec<_>>>()?;
    write(text, &ids).await
}

async fn write(text: &str, to: &[String]) -> Result<()> {
    ensure!(!text.trim().is_empty(), "not sent: the message is empty");
    let rendered = mention::render(text, to);
    submit(&Item::Message {
        body: rendered.body,
        html: rendered.html,
        mentions: rendered.mentions,
    })
    .await
}

fn read(number: &str) -> Result<()> {
    let number = number.parse().context("give the number of a message")?;
    let message = Home::locate()?.archive()?.read(number)?;
    println!("{}", frame::whole(&message));
    Ok(())
}

async fn ack(emoji: &str) -> Result<()> {
    let event = live_status(&Home::locate()?)?
        .last_delivered
        .context("no message has been delivered to you yet")?;
    submit(&Item::Reaction {
        event,
        key: emoji.to_owned(),
    })
    .await
}

async fn submit(item: &Item) -> Result<()> {
    let home = Home::locate()?;
    live_status(&home)?;
    let outbox = home.outbox()?;
    let id = outbox.put(item)?;
    let started = Instant::now();
    while started.elapsed() < ANSWER_LIMIT {
        match outbox.outcome(&id) {
            Outcome::Sent(event) => {
                println!("sent {event}");
                return Ok(());
            }
            Outcome::Refused(reason) => bail!("not sent, the server refused it: {reason}"),
            Outcome::Waiting => tokio::time::sleep(Duration::from_millis(100)).await,
        }
    }
    let reason = home
        .status()?
        .and_then(|status| status.problem)
        .unwrap_or_else(|| "the server has not answered".into());
    bail!("not sent yet, it stays queued and goes out by itself; do not send it again. {reason}")
}

fn live_status(home: &Home) -> Result<Status> {
    home.status()?.filter(Status::is_fresh).context(
        "not connected: `talk listen` is not running. The plugin starts it with a Claude Code session",
    )
}

fn show_status() -> Result<()> {
    let status = live_status(&Home::locate()?)?;
    println!("connected as {} in {}", status.user, status.room);
    println!("members: {}", status.members.join(", "));
    if status.undecryptable > 0 {
        println!(
            "{} message(s) cannot be decrypted yet",
            status.undecryptable
        );
    }
    if let Some(problem) = status.problem {
        println!("problem: {problem}");
    }
    Ok(())
}

fn make_code(server: &str, room: &str) -> Result<()> {
    let mut token = String::new();
    std::io::stdin().read_to_string(&mut token)?;
    let code = JoinCode {
        server: server.to_owned(),
        room: room.to_owned(),
        token: token.trim().to_owned(),
    };
    println!("{}", code.encode()?);
    Ok(())
}
