use mintaka::config::SearchObjective;
use mintaka::game_agent::{ComputingResource, GameError};
use mintaka::protocol::command::Command;
use mintaka::protocol::response::Response;
use mintaka::protocol::time::{TimeUnit, TimeValue};
use mintaka::protocol::results::BestMove;
use mintaka_interface::session::{ConfigCommand, Session};
use mintaka_interface::params::Params;
use rusty_renju::board::Board;
use rusty_renju::game_state::GameState;
use rusty_renju::history::History;
use rusty_renju::notation::color::{Color, UnknownColorError};
use rusty_renju::notation::pos::{MaybePos, Pos, PosError};
use rusty_renju::notation::rule::RuleKind;
use rusty_renju::utils::byte_size::ByteSize;
use rusty_renju::utils::empty::Empty;
use std::io::{BufRead, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

enum TextCommand<const R: RuleKind> {
    Config(ConfigCommand),
    Load(Box<GameState<R>>),
    Clear,
    Board,
    History,
    Version,
    Time,
    Set { pos: Pos, color: Color },
    Unset { pos: Pos, color: Color },
    Play(MaybePos),
    Undo,
    Gen,
    PlayGen(MaybePos),
    Zero,
    Ponder,
}

pub fn text_protocol<const R: RuleKind>() -> Result<(), GameError> {
    let Params { config, game_state } = Params::<R>::parse();
    let state = game_state.unwrap_or_else(GameState::empty);
    let aborted = Arc::new(AtomicBool::new(false));
    let mut session = Session::new(config, state, aborted.clone(), print_response);
    let (sender, receiver) = mpsc::channel();

    spawn_command_listener::<R>(aborted, sender);

    for command in receiver {
        stdio_out(execute_command(&mut session, command).map_err(|err| err.to_string()));
    }

    Ok(())
}

fn spawn_command_listener<const R: RuleKind>(
    aborted: Arc<AtomicBool>,
    sender: mpsc::Sender<TextCommand<R>>,
) {
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let line = line.unwrap();

            match line.trim() {
                "abort" => aborted.store(true, Ordering::Relaxed),
                "quit" => std::process::exit(0),
                line => match parse_command::<R>(line) {
                    Ok(command) => sender.send(command).unwrap(),
                    Err(error) => stdio_out(Err(error)),
                },
            }
        }
    });
}

fn parse_command<const R: RuleKind>(line: &str) -> Result<TextCommand<R>, String> {
    let mut args = line.split_whitespace();
    let command = args.next().ok_or("command not provided")?;

    Ok(match command {
        "workers" => match args.next().ok_or("workers not provided.")? {
            "auto" => TextCommand::Config(ConfigCommand::Workers(None)),
            workers => {
                let workers = workers
                    .parse::<u32>()
                    .ok()
                    .filter(|&workers| workers > 0)
                    .ok_or("invalid workers number.")?;

                TextCommand::Config(ConfigCommand::Workers(Some(workers)))
            }
        },
        "memory" => {
            let memory_size_in_kib = args.next().ok_or("memory not provided.")?
                .parse::<u64>()
                .map_err(|_| "invalid memory size.")?;

            TextCommand::Config(ConfigCommand::ResizeTT(ByteSize::from_kib(memory_size_in_kib)))
        }
        "time" => {
            fn parse_time(arg: Option<&str>) -> Result<u64, &'static str> {
                arg.ok_or("time not provided.")?
                    .parse::<u64>()
                    .map_err(|_| "invalid time.")
            }

            match args.next().ok_or("data type not provided.")? {
                "unit" => {
                    let time_unit = args.next().ok_or("time unit not provided.")?
                        .parse::<TimeUnit>()
                        .map_err(|_| "invalid time unit.")?;

                    TextCommand::Config(ConfigCommand::TimeUnit(time_unit))
                }
                "total" => {
                    let time = parse_time(args.next())?;

                    TextCommand::Config(ConfigCommand::TotalTime((time != 0).then_some(time)))
                }
                "turn" => {
                    let time = parse_time(args.next())?;

                    TextCommand::Config(ConfigCommand::TurnTime((time != 0).then_some(time)))
                }
                "increment" => {
                    TextCommand::Config(ConfigCommand::IncrementTime(parse_time(args.next())?))
                }
                "left" => TextCommand::Time,
                _ => return Err("unknown time type.".to_string()),
            }
        }
        "load" => {
            let state = match args.next().ok_or("data type not provided.")? {
                "board" => {
                    let source = line.split_once("board").unwrap().1.replace("\\n", "\n");
                    let board = source.parse::<Board<R>>()?;

                    GameState::try_from(board).map_err(|error| error.to_string())?
                }
                "history" => {
                    let history = args.next().ok_or("history not provided.")?.parse::<History>()?;

                    GameState::from(history)
                }
                _ => return Err("unknown data type.".to_string()),
            };

            TextCommand::Load(Box::new(state))
        }
        "clear" => TextCommand::Clear,
        "board" => TextCommand::Board,
        "history" => TextCommand::History,
        "version" => TextCommand::Version,
        "set" | "unset" => {
            let color = args.next().ok_or("color not provided.")?
                .parse()
                .map_err(|e: UnknownColorError| e.to_string())?;

            let pos = args.next().ok_or("position not provided.")?
                .parse()
                .map_err(|e: PosError| e.to_string())?;

            match command {
                "set" => TextCommand::Set { pos, color },
                _ => TextCommand::Unset { pos, color },
            }
        }
        "play" | "playgen" => {
            let pos = args.next().ok_or("position not provided.")?
                .parse()
                .map_err(|e: PosError| e.to_string())?;

            match command {
                "play" => TextCommand::Play(pos),
                _ => TextCommand::PlayGen(pos),
            }
        }
        "undo" => TextCommand::Undo,
        "gen" => TextCommand::Gen,
        "zero" => TextCommand::Zero,
        "ponder" => TextCommand::Ponder,
        _ => return Err("unknown command.".to_string()),
    })
}

fn execute_command<const R: RuleKind>(
    session: &mut Session<R>,
    command: TextCommand<R>,
) -> Result<TextProtocolResponse, GameError> {
    let response = match command {
        TextCommand::Config(config) => {
            session.configure(config)?;

            TextProtocolResponse::Ack
        }
        TextCommand::Load(state) => {
            session.load(*state);

            TextProtocolResponse::Ack
        }
        TextCommand::Clear => {
            session.command(Command::Clear)?;

            TextProtocolResponse::Ack
        }
        TextCommand::Board => TextProtocolResponse::Multiline {
            content: session.state().board.to_string(),
            log: false,
        },
        TextCommand::History => TextProtocolResponse::Response(session.state().history.to_string()),
        TextCommand::Version => TextProtocolResponse::Response(format!(
            "rule={}, rusty-renju={}, mintaka={}", R, rusty_renju::VERSION, mintaka::VERSION
        )),
        TextCommand::Time => {
            let timer = session.timer();

            TextProtocolResponse::Response(format!(
                "total={}, increment={}, turn={}",
                format_time_value(timer.time_unit, timer.total_remaining),
                format_time_value(timer.time_unit, Some(timer.increment)),
                format_time_value(timer.time_unit, timer.turn),
            ))
        }
        TextCommand::Set { pos, color } => {
            let hash = session.state().board.hash_key;
            session.command(Command::Set { hash, pos, color })?;

            TextProtocolResponse::Ack
        }
        TextCommand::Unset { pos, color } => {
            let hash = session.state().board.hash_key;
            session.command(Command::Unset { hash, pos, color })?;

            TextProtocolResponse::Ack
        }
        TextCommand::Play(pos) => match session.play(pos)?.result {
            Some(result) => TextProtocolResponse::Response(result.to_string()),
            None => TextProtocolResponse::Ack,
        },
        TextCommand::Undo => {
            session.undo()?;

            TextProtocolResponse::Ack
        }
        TextCommand::Gen => {
            let best = session.launch(SearchObjective::Best);

            TextProtocolResponse::Response(format_best_move(&best))
        }
        TextCommand::Ponder => {
            let best = session.launch(SearchObjective::Pondering);

            TextProtocolResponse::Response(format_best_move(&best))
        }
        TextCommand::PlayGen(pos) => {
            if let Some(result) = session.play(pos)?.result {
                stdio_out(Ok(log_board(session.state())));

                TextProtocolResponse::Response(result.to_string())
            } else {
                let best = session.launch(SearchObjective::Best);
                let result = session.play(best.best_move)?;
                session.apply_turn(&best);

                stdio_out(Ok(log_board(session.state())));

                if let Some(result) = result.result {
                    stdio_out(Ok(TextProtocolResponse::Log(format_best_move(&best))));
                    TextProtocolResponse::Response(result.to_string())
                } else {
                    TextProtocolResponse::Response(format_best_move(&best))
                }
            }
        }
        TextCommand::Zero => todo!(),
    };

    Ok(response)
}

enum TextProtocolResponse {
    Log(String),
    Multiline { content: String, log: bool },
    Response(String),
    Ack,
}

fn stdio_out(text_protocol_response: Result<TextProtocolResponse, String>) {
    match text_protocol_response {
        Ok(TextProtocolResponse::Log(message)) => {
            eprintln!("% {}", message);
            return;
        }
        Ok(TextProtocolResponse::Multiline { content, log: true }) => {
            eprintln!("%\x02\n{}\x03", content);
            return;
        }
        Ok(TextProtocolResponse::Multiline { content, log: false }) => {
            println!("=\x02\n{}\x03", content);
        }
        Ok(TextProtocolResponse::Response(response)) => {
            println!("= {}", response);
        }
        Ok(TextProtocolResponse::Ack) => {
            println!("=");
        }
        Err(error) => {
            println!("? {}", error);
        }
    }

    std::io::stdout().flush().expect("failed to flush stdout");
}

fn print_response(response: Response) {
    let log = match response {
        Response::Begins(ComputingResource { workers, time_unit, time_limit }) =>
            format!("begins: workers={workers}, time-unit={time_unit}, resource={time_limit:?}"),
        Response::Status { best_move, score, pv, total_nodes, depth, selective_depth, .. } =>
            format!("status: depth={depth}, sel_depth={selective_depth}, \
            score={score}, best_move={best_move}, total_nodes_in_1k={}, pv={pv:?}", total_nodes.in_1k),
    };

    stdio_out(Ok(TextProtocolResponse::Log(log)));
}

fn format_best_move(best: &BestMove) -> String {
    format!(
        "pos={}, score={}, depth={}, seldepth={}, knodes={}, elapsed={:?}",
        best.best_move, best.score, best.depth, best.selective_depth, best.total_nodes.in_1k, best.time_elapsed,
    )
}

fn log_board<const R: RuleKind>(state: &GameState<R>) -> TextProtocolResponse {
    TextProtocolResponse::Multiline {
        content: state.board.to_string_with_last_moves(state.history.last_action_pair()),
        log: true
    }
}

fn format_time_value(unit: TimeUnit, value: Option<TimeValue>) -> String {
    match (unit, value) {
        (TimeUnit::Clock, Some(value)) => {
            let duration = value.to_duration();

            format!("{}.{:03}s", duration.as_secs(), duration.subsec_millis())
        },
        (TimeUnit::Nodes, Some(value)) => format!("{} nodes", value.to_nodes()),
        _ => "infinite".to_string()
    }
}
