use mintaka::config::{Config, SearchObjective};
use mintaka::game_agent::{ComputingResource, GameError};
use mintaka::memo::transposition_table::TranspositionTable;
use mintaka::protocol::command::Command;
use mintaka::protocol::nodes::Nodes;
use mintaka::protocol::response::Response;
use mintaka::protocol::time::{TimeUnit, TimeValue};
use mintaka::protocol::timer::Timer;
use mintaka_interface::session::{ConfigCommand, Session};
use rusty_renju::board::Board;
use rusty_renju::game_state::GameState;
use rusty_renju::notation::color::Color;
use rusty_renju::notation::pos;
use rusty_renju::notation::pos::{MaybePos, Pos};
use rusty_renju::notation::rule::RuleKind;
use rusty_renju::utils::byte_size::ByteSize;
use rusty_renju::utils::empty::Empty;
use std::io::{BufRead, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

const PROTOCOL_MARGIN_IN_MS: u64 = 30;
const ENGINE_SYSTEM_MEMORY: ByteSize = ByteSize::from_mib(64);

enum PiskvorkCommand<const R: RuleKind> {
    Start,
    Begin,
    Info(ConfigCommand),
    MaxMemory(Option<ByteSize>),
    Board(Box<GameState<R>>),
    YxBoard(Box<GameState<R>>),
    Turn(Pos),
    Takeback,
    About,
    ShowForbid,
}

pub fn piskvork_protocol<const R: RuleKind>() -> Result<(), GameError> {
    let aborted = Arc::new(AtomicBool::new(false));
    let mut session = Session::<R>::new(Presets::FASTGAME, GameState::empty(), aborted.clone(), print_response);
    let (sender, receiver) = mpsc::channel();

    spawn_command_listener::<R>(aborted, sender);

    for command in receiver {
        match execute_command(&mut session, command) {
            Ok(Some(response)) => stdio_out(Ok(response)),
            Ok(None) => {}
            Err(err) => stdio_out(Err(PiskvorkError::Error(err.to_string()))),
        }
    }

    Ok(())
}

fn spawn_command_listener<const R: RuleKind>(
    aborted: Arc<AtomicBool>,
    sender: mpsc::Sender<PiskvorkCommand<R>>,
) {
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        let mut reader = stdin.lock();
        let mut line = String::new();

        loop {
            line.clear();
            if reader.read_line(&mut line).unwrap() == 0 {
                break;
            }

            line.make_ascii_uppercase();

            match line.trim() {
                "END" => std::process::exit(0),
                "STOP" | "YXSTOP" => aborted.store(true, Ordering::Relaxed),
                line => match parse_command::<R>(line, &mut reader) {
                    Ok(Some(command)) => sender.send(command).unwrap(),
                    Ok(None) => {}
                    Err(error) => stdio_out(Err(error)),
                },
            }
        }
    });
}

// https://plastovicka.github.io/protocl2en.htm
// https://github.com/accreator/Yixin-protocol/blob/master/protocol.pdf
fn parse_command<const R: RuleKind>(
    line: &str,
    reader: &mut impl BufRead,
) -> Result<Option<PiskvorkCommand<R>>, PiskvorkError> {
    let mut args = line.split_whitespace();
    let command = args.next().ok_or(PiskvorkError::Error("command not provided".to_string()))?;

    let command = match command {
        // basic commands
        "START" => {
            let size: usize = args
                .next()
                .ok_or(PiskvorkError::Error("missing size token.".to_string()))?
                .parse()
                .map_err(|_| PiskvorkError::Error("size parsing failed.".to_string()))?;

            if size != pos::U_BOARD_WIDTH {
                return Err(PiskvorkError::Error("unsupported size".to_string()));
            }

            PiskvorkCommand::Start
        }
        "BEGIN" => PiskvorkCommand::Begin,
        "INFO" => {
            match args.next() {
                Some(key @ ("TIMEOUT_MATCH" | "TIME_LEFT" | "TIMEOUT_TURN")) => {
                    let time = parse_time(args.next())
                        .map_err(|_| PiskvorkError::Error("invalid time value".to_string()))?;
                    let limit = (time != 0).then_some(time.saturating_sub(PROTOCOL_MARGIN_IN_MS));

                    PiskvorkCommand::Info(match key {
                        "TIMEOUT_TURN" => ConfigCommand::TurnTime(limit),
                        _ => ConfigCommand::TotalTime(limit),
                    })
                }
                Some("MAX_MEMORY") => {
                    let bytes = args.next().and_then(|value| value.parse::<u64>().ok())
                        .ok_or_else(|| PiskvorkError::Error("invalid memory value".to_string()))?;
                    let limit = (bytes != 0).then_some(ByteSize::from_bytes(bytes));

                    if limit.is_some_and(|size| size <= ENGINE_SYSTEM_MEMORY) {
                        return Err(PiskvorkError::Error("invalid memory value".to_string()));
                    }

                    PiskvorkCommand::MaxMemory(limit)
                }
                Some("THREAD_NUM") => {
                    let workers = args.next().and_then(|value| value.parse::<u32>().ok())
                        .ok_or_else(|| PiskvorkError::Error("invalid thread value".to_string()))?;

                    PiskvorkCommand::Info(ConfigCommand::Workers((workers != 0).then_some(workers)))
                }
                Some("RULE") => {
                    let rule = match args.next().and_then(|value| value.parse::<usize>().ok()) {
                        Some(0) => RuleKind::Freestyle,
                        Some(1) => RuleKind::Gomoku,
                        Some(2 | 4) => RuleKind::Renju,
                        Some(_) => return Err(PiskvorkError::Unknown),
                        None => return Err(PiskvorkError::Error("invalid rule value".to_string())),
                    };

                    if rule != R {
                        return Err(PiskvorkError::Error("unsupported rule".to_string()));
                    }

                    return Ok(None);
                }
                _ => return Ok(None),
            }
        }
        "BOARD" | "YXBOARD" => {
            const DONE_TOKEN: &str = "DONE";

            let mut sequence = vec![];

            let mut buf = String::new();
            loop {
                buf.clear();
                reader.read_line(&mut buf)
                    .map_err(|_| PiskvorkError::Error("failed to stdio".to_string()))?;

                if buf.trim() == DONE_TOKEN {
                    break;
                }

                let [x, y, color]: [&str; 3] = buf
                    .trim()
                    .split(',')
                    .collect::<Vec<&str>>()
                    .try_into()
                    .map_err(|_| PiskvorkError::Error("coordinate parsing failed".to_string()))?;

                let pos = parse_pos(x, y)?;

                match color {
                    "1" => sequence.push((pos, true)),
                    "2" => sequence.push((pos, false)),
                    "3" => {},
                    &_ => return Err(PiskvorkError::Error("unknown color token".to_string()))
                }
            }

            let own_color = sequence.first()
                .map(|&(_, own)| if own { Color::Black } else { Color::White })
                .unwrap_or(Color::Black);

            let mut game_state = GameState::<R>::empty();

            for (pos, own) in sequence {
                let pass = own != (game_state.board.player == own_color);
                if game_state.len() + usize::from(pass) + 1 > rusty_renju::history::MAX_HISTORY_SIZE {
                    return Err(PiskvorkError::Error("history is too long".to_string()));
                }

                if pass {
                    game_state.pass_mut();
                }

                if !game_state.board.is_legal_move(pos) {
                    return Err(PiskvorkError::Error("illegal move".to_string()));
                }

                let _: () = game_state.play_mut(pos);
            }

            let state = Box::new(game_state);

            match command {
                "BOARD" => PiskvorkCommand::Board(state),
                _ => PiskvorkCommand::YxBoard(state),
            }
        }
        "TURN" => PiskvorkCommand::Turn(parse_command_pos(&mut args)?),
        "RECTSTART" => return Err(PiskvorkError::Error("rectangular board is not supported".to_string())),
        "RESTART" => PiskvorkCommand::Start,
        "TAKEBACK" => {
            parse_command_pos(&mut args)?;
            PiskvorkCommand::Takeback
        }
        "ABOUT" => PiskvorkCommand::About,
        "YXSHOWFORBID" => PiskvorkCommand::ShowForbid,
        _ => return Err(PiskvorkError::Unknown),
    };

    Ok(Some(command))
}

fn execute_command<const R: RuleKind>(
    session: &mut Session<R>,
    command: PiskvorkCommand<R>,
) -> Result<Option<PiskvorkResponse>, GameError> {
    let response = match command {
        PiskvorkCommand::Start => {
            session.command(Command::Clear)?;
            PiskvorkResponse::Ok
        }
        PiskvorkCommand::Begin => generate_and_play(session)?,
        PiskvorkCommand::Info(config) => {
            session.configure(config)?;
            return Ok(None);
        }
        PiskvorkCommand::MaxMemory(max_size) => {
            let size = tt_size(session.initial_timer(), max_size);
            session.configure(ConfigCommand::ResizeTT(size))?;

            PiskvorkResponse::Message(format!("tt-size={} KiB", size.kib()))
        }
        PiskvorkCommand::Board(state) => {
            session.load(*state);
            generate_and_play(session)?
        }
        PiskvorkCommand::YxBoard(state) => {
            session.load(*state);
            return Ok(None);
        }
        PiskvorkCommand::Turn(pos) => {
            if let Some(result) = session.play(pos.into())?.result {
                return Ok(Some(PiskvorkResponse::Message(result.to_string())));
            }

            generate_and_play(session)?
        }
        PiskvorkCommand::Takeback => {
            session.undo()?;
            PiskvorkResponse::Ok
        }
        PiskvorkCommand::About => PiskvorkResponse::About(format!(
            "name=\"mintaka\", author=\"JeongHyeon Choi\", version=\"{}\", country=\"KOR\"",
            mintaka::VERSION,
        )),
        PiskvorkCommand::ShowForbid => {
            let board = &session.state().board;
            let positions = board.is_player_renju_black().then(||
                board.patterns.forbidden_field.iter_hot_pos().collect()
            );

            PiskvorkResponse::Forbid(positions)
        }
    };

    Ok(Some(response))
}

enum PiskvorkError {
    Error(String),
    Unknown,
}

enum PiskvorkResponse {
    Message(String),
    Debug(String),
    About(String),
    Pos(Pos),
    Forbid(Option<Vec<Pos>>),
    Ok,
}

fn stdio_out(piskvork_response: Result<PiskvorkResponse, PiskvorkError>) {
    match piskvork_response {
        Ok(PiskvorkResponse::Message(message)) => {
            println!("MESSAGE {}", message);
        }
        Ok(PiskvorkResponse::Debug(message)) => {
            println!("DEBUG {}", message);
        }
        Ok(PiskvorkResponse::About(message)) => {
            println!("{}", message);
        }
        Ok(PiskvorkResponse::Ok) => {
            println!("OK");
        }
        Ok(PiskvorkResponse::Pos(pos)) => {
            println!("{},{}", pos.col(), pos.row());
        }
        Ok(PiskvorkResponse::Forbid(positions)) => {
            match positions {
                Some(positions) => println!(
                    "FORBID {}.",
                    positions.iter()
                        .map(|pos| format!("{:02}{:02}", pos.col(), pos.row()))
                        .collect::<Vec<_>>()
                        .join("")
                ),
                None => println!("FORBID ."),
            }
        }
        Err(PiskvorkError::Error(message)) => {
            println!("ERROR {}", message);
        }
        Err(PiskvorkError::Unknown) => {
            println!("UNKNOWN");
        }
    };

    std::io::stdout().flush().expect("failed to flush stdout");
}

fn print_response(response: Response) {
    let response = match response {
        Response::Begins(ComputingResource { workers, time_unit, time_limit }) =>
            format!(
                "begins workers={workers},\
                 time-unit={time_unit}, \
                 running-budget={time_limit:?}"
            ),
        Response::Status { best_move, score, pv, total_nodes: total_nodes_in_1k, selective_depth, .. } =>
            format!(
                "status score={score}, \
                best-move={best_move:?}, \
                depth={selective_depth}, \
                total_nodes_in_1k={total_nodes_in_1k}, \
                pv={pv:?}"
            ),
    };

    stdio_out(Ok(PiskvorkResponse::Debug(response)));
}

fn generate_and_play<const R: RuleKind>(session: &mut Session<R>) -> Result<PiskvorkResponse, GameError> {
    let best = session.launch(SearchObjective::Best);
    let pos = best.best_move.ok()
        .unwrap_or_else(|| alternative_resign_move(&session.state().board));

    session.play(pos.into())?;
    session.apply_turn(&best);

    Ok(PiskvorkResponse::Pos(pos))
}

fn alternative_resign_move<const R: RuleKind>(board: &Board<R>) -> Pos {
    let resign_move = if board.is_player_renju_black() {
        let white_fives = board.patterns.five_pos[Color::White];

        board.patterns.forbidden_field.iter_hot_pos()
            .find(|&pos| white_fives.contains(&pos.into()))
            .or_else(|| white_fives.into_iter().find_map(MaybePos::ok))
    } else {
        board.patterns.five_pos[board.player].into_iter().find_map(MaybePos::ok)
    };

    resign_move.or_else(|| board.hot_field.first_pos()).unwrap_or(pos::CENTER)
}

fn tt_size(timer: Timer, max_size: Option<ByteSize>) -> ByteSize {
    const GENERAL_KNPMS: Nodes = Nodes::from_in_1k(2);

    let optimal_size = timer.turn
        .or_else(|| timer.total_remaining.map(|time| time / 20))
        .map(|time| {
            let nodes = match timer.time_unit {
                TimeUnit::Clock => GENERAL_KNPMS * time.to_duration().as_millis() as u32,
                TimeUnit::Nodes => time.to_nodes()
            };

            TranspositionTable::optimal_size(nodes)
        });

    match (optimal_size, max_size) {
        (Some(optimal), Some(max)) => optimal.min(max - ENGINE_SYSTEM_MEMORY),
        (Some(size), None) => size,
        (None, Some(max)) => max - ENGINE_SYSTEM_MEMORY,
        (None, None) => ByteSize::from_mib(2048)
    }
}

fn parse_command_pos<'a>(args: &mut impl Iterator<Item = &'a str>) -> Result<Pos, PiskvorkError> {
    let x = args.next().ok_or(PiskvorkError::Error("missing coordinate token.".to_string()))?;

    match args.next() {
        Some(y) if !x.contains(',') => parse_pos(x, y),
        _ => parse_pos_token(x),
    }
}

fn parse_pos_token(token: &str) -> Result<Pos, PiskvorkError> {
    let [x, y]: [&str; 2] = token
        .split(',')
        .collect::<Vec<&str>>()
        .try_into()
        .map_err(|_| PiskvorkError::Error("coordinate parsing failed".to_string()))?;

    parse_pos(x, y)
}

fn parse_pos(x: &str, y: &str) -> Result<Pos, PiskvorkError> {
    let x = x.parse::<u8>().map_err(|_| PiskvorkError::Error("invalid x range.".to_string()))?;
    let y = y.parse::<u8>().map_err(|_| PiskvorkError::Error("invalid y range.".to_string()))?;

    if x < pos::BOARD_WIDTH && y < pos::BOARD_WIDTH {
        Ok(Pos::from_cartesian(y, x))
    } else {
        Err(PiskvorkError::Error("position out of range.".to_string()))
    }
}

fn parse_time(arg: Option<&str>) -> Result<u64, &'static str> {
    arg
        .ok_or("missing info value.")
        .and_then(|token| token.parse::<u64>().map_err(|_| "time parsing failed."))
}

struct Presets; impl Presets {
    #[allow(unused)]
    const FASTGAME: Config = Config {
        draw_in: Some(201),
        max_depth: None,
        max_quiescence_depth: None,

        tt_size: ByteSize::from_mib(64),
        workers: 1,
        pondering: false,
        initial_timer: Timer {
            time_unit: TimeUnit::Clock,
            total_remaining: Some(TimeValue::from_duration(Duration::from_secs(120))),
            increment: TimeValue::ZERO,
            turn: Some(TimeValue::from_duration(Duration::from_secs(5))),
        },
        spawn_depth_specialist: false,
    };

    #[allow(unused)]
    const STANDARD: Config = Config {
        draw_in: Some(201),
        max_depth: None,
        max_quiescence_depth: None,

        tt_size: ByteSize::from_mib(128),
        workers: 1,
        pondering: false,
        initial_timer: Timer {
            time_unit: TimeUnit::Clock,
            total_remaining: Some(TimeValue::from_duration(Duration::from_secs(180))),
            increment: TimeValue::ZERO,
            turn: Some(TimeValue::from_duration(Duration::from_secs(30))),
        },
        spawn_depth_specialist: false,
    };

    #[allow(unused)]
    const FINAL: Config = Config {
        draw_in: Some(201),
        max_depth: None,
        max_quiescence_depth: None,

        tt_size: ByteSize::from_mib(768),
        workers: 1,
        pondering: false,
        initial_timer: Timer {
            time_unit: TimeUnit::Clock,
            total_remaining: Some(TimeValue::from_duration(Duration::from_secs(1000))),
            increment: TimeValue::ZERO,
            turn: Some(TimeValue::from_duration(Duration::from_secs(300))),
        },
        spawn_depth_specialist: false,
    };
}
