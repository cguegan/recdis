//! Recdis NMEA simulator: plays a scenario (own ship on a route, AIS
//! targets, injected faults) as NMEA 0183 over stdout, UDP and TCP.
//! Signal K and IEC 61162-450 output come later.

mod motion;
mod output;
mod scenario;
mod sim;
mod time;

use std::process::ExitCode;
use std::time::{Duration, Instant};

use output::Sink;
use scenario::Scenario;
use sim::Sim;

const USAGE: &str = "\
usage: recdis-sim SCENARIO.toml [options]

  --udp HOST:PORT    send each sentence as a UDP datagram (repeatable)
  --tcp ADDR:PORT    serve sentences to TCP clients (repeatable)
  --stdout           write sentences to standard output (default if no
                     other output is given)
  --fast             run as fast as possible instead of in real time
  --duration SECS    stop after this many simulated seconds (default: end
                     of a route that does not loop, else run until stopped)
";

struct Options {
    scenario: String,
    sinks: Vec<Sink>,
    fast: bool,
    duration: Option<f64>,
}

fn options(args: &[String]) -> Result<Options, String> {
    let mut scenario = None;
    let mut sinks = Vec::new();
    let mut stdout = false;
    let mut fast = false;
    let mut duration = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--udp" => sinks.push(Sink::udp(&value()?).map_err(|e| e.to_string())?),
            "--tcp" => {
                let addr = value()?;
                let sink = Sink::tcp(&addr).map_err(|e| format!("{addr}: {e}"))?;
                if let Some(local) = sink.local_addr() {
                    eprintln!("recdis-sim: serving TCP on {local}");
                }
                sinks.push(sink);
            }
            "--stdout" => stdout = true,
            "--fast" => fast = true,
            "--duration" => {
                let v = value()?;
                duration = Some(v.parse::<f64>().map_err(|_| format!("bad duration {v}"))?);
            }
            "-h" | "--help" => return Err(String::new()),
            s if s.starts_with('-') => return Err(format!("unknown option {s}")),
            s if scenario.is_none() => scenario = Some(s.to_string()),
            s => return Err(format!("unexpected argument {s}")),
        }
    }
    if stdout || sinks.is_empty() {
        sinks.push(Sink::Stdout);
    }
    Ok(Options {
        scenario: scenario.ok_or("no scenario file given")?,
        sinks,
        fast,
        duration,
    })
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut opts = match options(&args) {
        Ok(o) => o,
        Err(e) => {
            if !e.is_empty() {
                eprintln!("recdis-sim: {e}");
            }
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let scenario = match std::fs::read_to_string(&opts.scenario)
        .map_err(|e| e.to_string())
        .and_then(|t| Scenario::parse(&t))
    {
        Ok(s) => s,
        Err(e) => {
            eprintln!("recdis-sim: {}: {e}", opts.scenario);
            return ExitCode::FAILURE;
        }
    };
    eprintln!("recdis-sim: playing \"{}\"", scenario.name);
    let mut sim = Sim::new(scenario);
    let dt = sim.tick_s();
    let end = opts.duration.unwrap_or_else(|| sim.route_s());
    let wall = Instant::now();
    let mut tick: u32 = 0;
    loop {
        let t = f64::from(tick) * dt;
        if t > end {
            break;
        }
        let lines = sim.tick(t, dt);
        for sink in &mut opts.sinks {
            if let Err(e) = sink.send(&lines) {
                eprintln!("recdis-sim: output failed: {e}");
                return ExitCode::FAILURE;
            }
        }
        tick += 1;
        if !opts.fast {
            let next = Duration::from_secs_f64(f64::from(tick) * dt);
            if let Some(wait) = next.checked_sub(wall.elapsed()) {
                std::thread::sleep(wait);
            }
        }
    }
    ExitCode::SUCCESS
}
