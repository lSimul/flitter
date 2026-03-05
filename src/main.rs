use anyhow::anyhow;
use notify::EventKind;
use notify::RecursiveMode;
use notify::Watcher;
use notify::recommended_watcher;
use regex;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::sync::mpsc::Sender;
use std::sync::mpsc::channel;
use std::vec;
use std::{
    path::PathBuf,
    thread,
    time::{self, Duration},
};

use timer::Timer;

use crate::settings::Action;

mod bigtext;
mod rotty;
mod settings;
mod split_file;
mod timer;
mod timer_state;
mod utils;
mod view;

static TARGET_FPS: i32 = 60;

fn main() -> anyhow::Result<()> {
    let cfg = Cfg::from_args(std::env::args().collect())?;

    let mut timer = Timer::new(&cfg.path, &cfg.config_path)?;

    let target_frame_time = Duration::from_secs_f32(1.0 / (TARGET_FPS as f32));
    let mut frame_time = target_frame_time;

    let (tx, rx) = channel();
    if let Some(poe_log) = cfg.poe_log {
        channel_log_file(poe_log, tx);
    }

    loop {
        let start_instant = time::Instant::now();
        let delta_seconds = target_frame_time.max(frame_time).as_secs_f32();
        if !timer.update(delta_seconds)? {
            break;
        }

        if let Ok(msg) = rx.try_recv() {
            if timer.next_split().unwrap() == msg {
                timer.apply_actions(vec![Action::Split])?;
            }
        }

        frame_time = start_instant.elapsed();
        if frame_time < target_frame_time {
            thread::sleep(target_frame_time - frame_time);
        }
    }

    Ok(())
}

fn channel_log_file(p: PathBuf, tx_main: Sender<String>) {
    thread::spawn(move || {
        let (tx, rx) = channel();

        let mut watcher = recommended_watcher(tx).unwrap();
        watcher.watch(&p, RecursiveMode::NonRecursive).unwrap();

        let mut file = fs::File::open(p).unwrap();
        let mut position = file.metadata().unwrap().len();

        let rxs = vec![
            // panicking_rx(r"is now level (\d+)$"),
            panicking_rx(r"You have entered (.+)\.$"),
        ];

        for event in rx {
            let event = event.unwrap();
            if !matches!(event.kind, EventKind::Modify(_)) {
                continue;
            }

            let len = file.metadata().unwrap().len();
            if len <= position {
                continue;
            }

            file.seek(SeekFrom::Start(position)).unwrap();

            let mut buf = vec![0; (len - position) as usize];
            file.read_exact(&mut buf).unwrap();

            let text = String::from_utf8_lossy(&buf);

            for line in text.lines() {
                for r in rxs.iter() {
                    let caps = r.captures(line);
                    if caps.is_none() {
                        continue;
                    }

                    let caps = caps.unwrap();
                    if let Some(c) = caps.get(1) {
                        tx_main.send(String::from(c.as_str())).unwrap();
                        break;
                    }
                }
            }

            position = len;
        }
    });
}

fn panicking_rx(s: &str) -> regex::Regex {
    regex::Regex::new(s).unwrap()
}

struct Cfg {
    path: PathBuf,
    config_path: PathBuf,

    poe_log: Option<PathBuf>,
}

impl Cfg {
    fn from_args(args: Vec<String>) -> Result<Self, anyhow::Error> {
        if args.len() < 2 {
            return Err(anyhow!(
                "Usage: {} <path_to_splits_file> [--poe=<path_to_log_txt>]",
                args[0],
            ));
        }

        let mut path: Option<PathBuf> = None;
        let mut poe_log: Option<PathBuf> = None;
        let mut config_path: Option<PathBuf> = None;

        for a in args.iter() {
            if a.starts_with("--poe=") {
                poe_log = Some(PathBuf::from(a.strip_prefix("--poe=").unwrap()));
            } else if a.starts_with("--config=") {
                config_path = Some(PathBuf::from(a.strip_prefix("--config=").unwrap()));
            } else {
                path = Some(PathBuf::from(&a));
            }
        }

        let path = path.ok_or(anyhow!(
            "Usage: {} <path_to_splits_file> [--poe=<path_to_log_txt>]",
            args[0],
        ))?;

        let config_path = if let Some(c) = config_path {
            c
        } else {
            PathBuf::from(std::env::var("HOME").unwrap())
                .join(".config")
                .join("flitter-timer")
                .join("config.json")
        };

        Ok(Self {
            path,
            config_path,
            poe_log,
        })
    }
}
