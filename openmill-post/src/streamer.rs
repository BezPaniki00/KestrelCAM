//! GRBL-family G-code transport streamer protocol with modal verification,
//! real-time status/feed-hold/resume/reset control, and deterministic loopback transport
//! (Etap E15F).

use anyhow::{bail, ensure, Result};
use openmill_core::Units;
use std::collections::VecDeque;

/// Abstract byte/line controller transport (serial port, TCP bridge, or [`LoopbackTransport`]).
pub trait MachineTransport {
    fn write_line(&mut self, line: &str) -> Result<()>;
    fn write_byte(&mut self, byte: u8) -> Result<()>;
    fn read_line(&mut self) -> Result<Option<String>>;
}

/// Real TCP socket transport for GRBL/FluidNC Wi-Fi or serial-to-TCP bridges (stdlib only).
pub struct TcpBridgeTransport {
    writer: std::net::TcpStream,
    reader: std::io::BufReader<std::net::TcpStream>,
}

impl TcpBridgeTransport {
    /// Connect to a `host:port` TCP bridge (e.g. FluidNC Telnet `192.168.4.1:23`).
    pub fn connect(addr: &str, timeout: std::time::Duration) -> Result<Self> {
        use std::net::ToSocketAddrs;
        let sock_addr = addr
            .trim()
            .to_socket_addrs()
            .map_err(|e| anyhow::anyhow!("Invalid TCP bridge address '{addr}': {e}"))?
            .next()
            .ok_or_else(|| anyhow::anyhow!("Could not resolve TCP bridge address '{addr}'"))?;
        let stream = std::net::TcpStream::connect_timeout(&sock_addr, timeout)
            .map_err(|e| anyhow::anyhow!("Failed to connect to TCP bridge '{addr}': {e}"))?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        let _ = stream.set_nodelay(true);
        let reader_stream = stream.try_clone()?;
        Ok(Self {
            writer: stream,
            reader: std::io::BufReader::new(reader_stream),
        })
    }
}

impl MachineTransport for TcpBridgeTransport {
    fn write_line(&mut self, line: &str) -> Result<()> {
        use std::io::Write;
        self.writer.write_all(line.as_bytes())?;
        self.writer.write_all(b"\n")?;
        self.writer.flush()?;
        Ok(())
    }

    fn write_byte(&mut self, byte: u8) -> Result<()> {
        use std::io::Write;
        self.writer.write_all(&[byte])?;
        self.writer.flush()?;
        Ok(())
    }

    fn read_line(&mut self) -> Result<Option<String>> {
        use std::io::BufRead;
        let mut buf = String::new();
        match self.reader.read_line(&mut buf) {
            Ok(0) => anyhow::bail!("TCP bridge closed connection (EOF)"),
            Ok(_) => Ok(Some(buf.trim_end_matches(&['\r', '\n'][..]).to_string())),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                Ok(None)
            }
            Err(e) => Err(e.into()),
        }
    }
}

/// Deterministic in-memory transport simulating GRBL `ok`, `error:N`, `ALARM:N`, and `?` responses.
#[derive(Debug, Default)]
pub struct LoopbackTransport {
    pub sent_lines: Vec<String>,
    pub sent_realtime: Vec<u8>,
    pub rx_queue: VecDeque<String>,
    pub force_error_on_substring: Option<(String, u8)>,
    pub force_alarm_on_substring: Option<(String, u8)>,
    pub machine_pos: [f64; 3],
    pub state_label: &'static str,
}

impl LoopbackTransport {
    pub fn new() -> Self {
        Self {
            state_label: "Idle",
            ..Default::default()
        }
    }
}

impl MachineTransport for LoopbackTransport {
    fn write_line(&mut self, line: &str) -> Result<()> {
        let trimmed = line.trim().to_string();
        self.sent_lines.push(trimmed.clone());
        if let Some((pat, code)) = &self.force_alarm_on_substring {
            if trimmed.contains(pat) {
                self.state_label = "Alarm";
                self.rx_queue.push_back(format!("ALARM:{code}"));
                return Ok(());
            }
        }
        if let Some((pat, code)) = &self.force_error_on_substring {
            if trimmed.contains(pat) {
                self.rx_queue.push_back(format!("error:{code}"));
                return Ok(());
            }
        }
        self.rx_queue.push_back("ok".to_string());
        Ok(())
    }

    fn write_byte(&mut self, byte: u8) -> Result<()> {
        self.sent_realtime.push(byte);
        match byte {
            b'?' => self.rx_queue.push_back(format!(
                "<{}|MPos:{:.3},{:.3},{:.3}|FS:0,0>",
                self.state_label, self.machine_pos[0], self.machine_pos[1], self.machine_pos[2]
            )),
            b'!' => self.state_label = "Hold",
            b'~' => self.state_label = "Run",
            0x18 => {
                self.state_label = "Idle";
                self.rx_queue.push_back("Grbl 1.1h ['$' for help]".to_string());
            }
            _ => {}
        }
        Ok(())
    }

    fn read_line(&mut self) -> Result<Option<String>> {
        Ok(self.rx_queue.pop_front())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamState {
    Idle,
    Running,
    Hold,
    Alarm,
    Disconnected,
    Completed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StreamReport {
    pub lines_total: usize,
    pub lines_acked: usize,
    pub state: StreamState,
    pub last_status: Option<String>,
    pub faults: Vec<String>,
    pub disconnected_at_line: Option<usize>,
}

/// Modal-verified GRBL G-code streamer over an arbitrary [`MachineTransport`].
pub struct GrblStreamer<T: MachineTransport> {
    transport: T,
    expected_units: Units,
    state: StreamState,
    last_acked_line: usize,
}

impl<T: MachineTransport> GrblStreamer<T> {
    pub fn new(transport: T, expected_units: Units) -> Self {
        Self {
            transport,
            expected_units,
            state: StreamState::Idle,
            last_acked_line: 0,
        }
    }

    pub fn transport(&self) -> &T {
        &self.transport
    }

    pub fn transport_mut(&mut self) -> &mut T {
        &mut self.transport
    }

    pub fn state(&self) -> StreamState {
        self.state
    }

    pub fn last_acked_line(&self) -> usize {
        self.last_acked_line
    }

    pub fn query_status(&mut self) -> Result<Option<String>> {
        self.transport.write_byte(b'?')?;
        self.transport.read_line()
    }

    pub fn feed_hold(&mut self) -> Result<()> {
        self.transport.write_byte(b'!')?;
        if !matches!(self.state, StreamState::Alarm | StreamState::Disconnected) {
            self.state = StreamState::Hold;
        }
        Ok(())
    }

    pub fn cycle_start(&mut self) -> Result<()> {
        ensure!(!matches!(self.state, StreamState::Alarm | StreamState::Disconnected),
            "Cannot resume after an alarm or disconnect without reset");
        self.transport.write_byte(b'~')?;
        if self.state == StreamState::Hold {
            self.state = StreamState::Running;
        }
        Ok(())
    }

    pub fn soft_reset(&mut self) -> Result<()> {
        self.transport.write_byte(0x18)?;
        self.state = StreamState::Idle;
        self.last_acked_line = 0;
        Ok(())
    }

    /// Pre-flight check that any work offset (`G54`–`G59.3`) commanded in the
    /// program matches `expected_offset` when supplied.
    pub fn verify_work_offset(&self, program: &str, expected_offset: Option<&str>) -> Result<()> {
        let Some(raw_expected) = expected_offset else {
            return Ok(());
        };
        let trimmed = raw_expected.trim().to_ascii_uppercase();
        let expected = compact_block(&trimmed)
            .ok()
            .and_then(|compact| g_words(&compact).next())
            .unwrap_or(trimmed);
        for raw in program.lines() {
            let clean = compact_block(raw)?;
            for tok in g_words(&clean) {
                if matches!(
                    tok.as_str(),
                    "G54" | "G55" | "G56" | "G57" | "G58" | "G59" | "G59.1" | "G59.2" | "G59.3"
                ) && tok != expected
                {
                    bail!(
                        "Work offset mismatch: program selects {tok} but controller expects {expected}"
                    );
                }
            }
        }
        Ok(())
    }

    /// Pre-flight check that G-code program modal units (`G20`/`G21`) agree with `expected_units`.
    pub fn verify_modal_units(&self, program: &str) -> Result<()> {
        let mut seen_g20 = false;
        let mut seen_g21 = false;
        for raw in program.lines() {
            let clean = compact_block(raw)?;
            for tok in g_words(&clean) {
                if tok == "G20" {
                    seen_g20 = true;
                } else if tok == "G21" {
                    seen_g21 = true;
                }
            }
        }
        match self.expected_units {
            Units::Metric => ensure!(
                !seen_g20,
                "Modal unit mismatch: program contains G20 (inches) but controller expects G21 (mm)"
            ),
            Units::Imperial => ensure!(
                !seen_g21,
                "Modal unit mismatch: program contains G21 (mm) but controller expects G20 (inches)"
            ),
        }
        Ok(())
    }

    /// Stream G-code lines synchronously with per-line ack/error/alarm handling.
    pub fn stream_program(&mut self, program: &str) -> Result<StreamReport> {
        ensure!(
            !matches!(self.state, StreamState::Alarm | StreamState::Disconnected),
            "Streamer is in {:?} state; perform soft_reset and re-verify modal units (G20/G21) and work zero (G54–G59) before resuming",
            self.state
        );
        self.verify_modal_units(program)?;
        self.state = StreamState::Running;
        self.last_acked_line = 0;
        let commands: Vec<String> = program
            .lines()
            .map(strip_gcode_comment)
            .collect::<Result<Vec<_>>>()?
            .into_iter()
            .filter(|l| !l.is_empty())
            .collect();
        let total = commands.len();
        let mut acked = 0usize;
        let mut faults = Vec::new();

        for cmd in &commands {
            if let Err(err) = self.transport.write_line(cmd) {
                self.state = StreamState::Disconnected;
                bail!(
                    "Transport disconnected while sending line {} (`{cmd}`): {err}. Re-verify modal units (G20/G21) and work zero (G54–G59) before resuming.",
                    acked + 1
                );
            }
            let mut got_ack = false;
            for _ in 0..32 {
                let resp_opt = match self.transport.read_line() {
                    Ok(line) => line,
                    Err(err) => {
                        self.state = StreamState::Disconnected;
                        bail!(
                            "Transport disconnected while awaiting ack after line {acked} (`{cmd}`): {err}. Re-verify modal units (G20/G21) and work zero (G54–G59) before resuming."
                        );
                    }
                };
                let Some(resp) = resp_opt else {
                    break;
                };
                if resp == "ok" {
                    acked += 1;
                    self.last_acked_line = acked;
                    got_ack = true;
                    break;
                } else if resp.starts_with("ALARM:") {
                    self.state = StreamState::Alarm;
                    faults.push(format!("{resp} while executing `{cmd}`"));
                    bail!("Streaming halted by controller {resp} on `{cmd}`");
                } else if resp.starts_with("error:") {
                    self.state = StreamState::Hold;
                    faults.push(format!("{resp} while executing `{cmd}`"));
                    bail!("Streaming halted by controller {resp} on `{cmd}`");
                }
            }
            if !got_ack {
                self.state = StreamState::Disconnected;
                bail!(
                    "No 'ok' acknowledgement received after line {acked} (`{cmd}`). Re-verify modal units (G20/G21) and work zero (G54–G59) before resuming."
                );
            }
        }

        let last_status = self.query_status()?;
        self.state = StreamState::Completed;
        Ok(StreamReport {
            lines_total: total,
            lines_acked: acked,
            state: self.state,
            last_status,
            faults,
            disconnected_at_line: None,
        })
    }
}

fn strip_gcode_comment(line: &str) -> Result<String> {
    let mut out = String::with_capacity(line.len());
    let mut in_paren = false;
    for ch in line.chars() {
        match ch {
            ';' if !in_paren => break,
            '(' if !in_paren => in_paren = true,
            ')' if in_paren => in_paren = false,
            '(' | ')' => bail!("Malformed G-code comment"),
            _ if !in_paren => out.push(ch),
            _ => {}
        }
    }
    ensure!(!in_paren, "Unterminated G-code comment");
    Ok(out.trim().to_owned())
}

fn compact_block(line: &str) -> Result<String> {
    let mut text = strip_gcode_comment(line)?;
    text.retain(|c| !c.is_ascii_whitespace());
    text.make_ascii_uppercase();
    Ok(text)
}

fn canonical_g_word(tail: &str) -> Option<String> {
    let tail = tail.strip_prefix('+').unwrap_or(tail);
    let number = tail
        .split(|c: char| !c.is_ascii_digit() && c != '.')
        .next()
        .unwrap_or("");
    if number.is_empty() || !number.bytes().any(|b| b.is_ascii_digit()) {
        return None;
    }
    let (integer, fraction) = match number.split_once('.') {
        Some((int_part, rest)) => {
            if rest.contains('.') {
                return None;
            }
            (int_part, rest)
        }
        None => (number, ""),
    };
    let int_norm = if integer.is_empty() {
        ""
    } else {
        let stripped = integer.trim_start_matches('0');
        if stripped.is_empty() { "0" } else { stripped }
    };
    let frac_norm = fraction.trim_end_matches('0');
    let mut word = String::with_capacity(1 + int_norm.len() + 1 + frac_norm.len());
    word.push('G');
    word.push_str(if int_norm.is_empty() { "0" } else { int_norm });
    if !frac_norm.is_empty() {
        word.push('.');
        word.push_str(frac_norm);
    }
    Some(word)
}

fn g_words(block: &str) -> impl Iterator<Item = String> + '_ {
    block.split('G').skip(1).filter_map(canonical_g_word)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_modal_words_are_checked_before_any_loopback_write() {
        let mut s = GrblStreamer::new(LoopbackTransport::new(), Units::Metric);
        for program in ["N10G90G20X1", "G21\ng020.0g1x2", "(note;ok)G20"] {
            assert!(s.stream_program(program).is_err(), "{program}");
            assert!(s.transport().sent_lines.is_empty());
        }
        assert!(s.verify_work_offset("N20G21G55X1", Some("G54")).is_err());
        assert!(s.verify_work_offset("G59.1G0X2", Some("G59")).is_err());
        s.verify_work_offset("G21G54X1 (G55)", Some("G54")).unwrap();
        s.verify_modal_units("N10G21G0X20 (G20); G20").unwrap();
    }

    #[test]
    fn g_words_preserves_g0_and_normalizes_expected_work_offset() {
        let words: Vec<String> = g_words("N10G0X1G00Y2G+00.00G59.10G").collect();
        assert_eq!(words, vec!["G0", "G0", "G0", "G59.1"]);
        assert!(canonical_g_word("1.2.3").is_none());
        assert!(canonical_g_word("XYZ").is_none());

        let s = GrblStreamer::new(LoopbackTransport::new(), Units::Metric);
        s.verify_work_offset("G54 X1", Some("G054")).unwrap();
        s.verify_work_offset("G054 X1", Some("G54")).unwrap();
        s.verify_work_offset("G59.1 X1", Some("G59.10")).unwrap();
        assert!(s.verify_work_offset("G55 X1", Some("G054")).is_err());
    }

    #[test]
    fn grbl_streamer_sends_program_queries_status_and_handles_hold_resume() {
        let mut streamer = GrblStreamer::new(LoopbackTransport::new(), Units::Metric);
        let prog = "%\n(Header)\nG90 G21\nG0 X0 Y0 Z5\nG1 Z-1 F300\nM30\n";
        let report = streamer.stream_program(prog).expect("stream succeeds");
        assert_eq!(report.state, StreamState::Completed);
        assert_eq!(report.lines_total, 5); // %, G90 G21, G0..., G1..., M30
        assert_eq!(report.lines_acked, 5);
        assert!(report
            .last_status
            .as_deref()
            .is_some_and(|s| s.starts_with("<Idle|")));

        streamer.feed_hold().unwrap();
        assert_eq!(streamer.state(), StreamState::Hold);
        streamer.cycle_start().unwrap();
        assert_eq!(streamer.state(), StreamState::Running);
        streamer.soft_reset().unwrap();
        assert_eq!(streamer.state(), StreamState::Idle);
    }

    #[test]
    fn grbl_streamer_rejects_unit_mismatch_and_halts_on_alarm() {
        let mut s_units = GrblStreamer::new(LoopbackTransport::new(), Units::Metric);
        assert!(s_units.stream_program("G20\nG0 X1\n").is_err());

        let mut transport = LoopbackTransport::new();
        transport.force_alarm_on_substring = Some(("X999".to_string(), 2));
        let mut s_alarm = GrblStreamer::new(transport, Units::Metric);
        let err = s_alarm
            .stream_program("G21\nG0 X999\nM30\n")
            .expect_err("soft limit ALARM:2 should abort stream");
        assert!(err.to_string().contains("ALARM:2"));
        assert_eq!(s_alarm.state(), StreamState::Alarm);
        s_alarm.feed_hold().unwrap();
        assert_eq!(s_alarm.state(), StreamState::Alarm);
        assert!(s_alarm.cycle_start().is_err());
        assert!(!s_alarm.transport().sent_realtime.contains(&b'~'));
    }

    #[test]
    fn grbl_streamer_handles_transport_disconnect_and_verifies_work_offset() {
        struct DropAfterOneLine {
            sent: usize,
        }
        impl MachineTransport for DropAfterOneLine {
            fn write_line(&mut self, _line: &str) -> Result<()> {
                self.sent += 1;
                if self.sent > 1 {
                    anyhow::bail!("serial port unplugged");
                }
                Ok(())
            }
            fn write_byte(&mut self, _byte: u8) -> Result<()> {
                Ok(())
            }
            fn read_line(&mut self) -> Result<Option<String>> {
                Ok(Some("ok".into()))
            }
        }

        let mut streamer = GrblStreamer::new(DropAfterOneLine { sent: 0 }, Units::Metric);
        streamer.verify_work_offset("G21 G54\nG0 X0\n", Some("G54")).unwrap();
        assert!(streamer
            .verify_work_offset("G21 G55\nG0 X0\n", Some("G54"))
            .is_err());

        let err = streamer
            .stream_program("G21 G54\nG0 X10\nM30\n")
            .expect_err("disconnect must halt stream");
        assert_eq!(streamer.state(), StreamState::Disconnected);
        assert_eq!(streamer.last_acked_line(), 1);
        let msg = err.to_string();
        assert!(msg.contains("G20/G21") && msg.contains("G54–G59"), "{msg}");

        // Must refuse streaming until soft_reset() clears Disconnected state
        assert!(streamer.stream_program("G21\n").is_err());
        streamer.soft_reset().unwrap();
        assert_eq!(streamer.state(), StreamState::Idle);
    }

    #[test]
    fn tcp_bridge_streams_gcode_verifies_wcs_and_handles_disconnect() {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;
        use std::time::Duration;

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock GRBL server");
        let addr = listener.local_addr().unwrap().to_string();

        let server = std::thread::spawn(move || {
            use std::io::Read;
            // Session 1: normal stream + single-byte realtime '?' status query
            let (mut sock, _) = listener.accept().unwrap();
            sock.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut sent = Vec::new();
            let mut line_buf = Vec::new();
            let mut byte = [0u8; 1];
            loop {
                match sock.read(&mut byte) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => match byte[0] {
                        b'?' if line_buf.is_empty() => {
                            let _ = sock.write_all(b"<Idle|MPos:1.000,2.000,3.000|FS:0,0>\n");
                            let _ = sock.flush();
                        }
                        b'\n' => {
                            let trimmed = String::from_utf8_lossy(&line_buf).trim().to_string();
                            line_buf.clear();
                            if !trimmed.is_empty() {
                                sent.push(trimmed);
                                let _ = sock.write_all(b"ok\n");
                                let _ = sock.flush();
                            }
                        }
                        b'\r' => {}
                        b => line_buf.push(b),
                    },
                }
            }
            // Session 2: disconnect immediately after first line
            if let Ok((mut sock2, _)) = listener.accept() {
                let mut r2 = BufReader::new(sock2.try_clone().unwrap());
                let mut buf = String::new();
                let _ = r2.read_line(&mut buf);
                let _ = sock2.write_all(b"ok\n");
                let _ = sock2.flush();
                drop(sock2);
            }
            sent
        });

        let transport = TcpBridgeTransport::connect(&addr, Duration::from_secs(2)).unwrap();
        let mut streamer = GrblStreamer::new(transport, Units::Metric);
        let prog = "G90 G21 G54\nG0 X0 Y0 Z5\nG1 Z-1 F300\nM30\n";
        streamer.verify_work_offset(prog, Some("G54")).unwrap();
        let report = streamer.stream_program(prog).unwrap();
        assert_eq!(report.state, StreamState::Completed);
        assert_eq!(report.lines_acked, 4);
        assert!(report
            .last_status
            .as_deref()
            .is_some_and(|s| s.contains("MPos:1.000,2.000,3.000")));
        drop(streamer);

        // Second session drops mid-stream -> StreamState::Disconnected
        let transport2 = TcpBridgeTransport::connect(&addr, Duration::from_secs(2)).unwrap();
        let mut streamer2 = GrblStreamer::new(transport2, Units::Metric);
        let err = streamer2
            .stream_program("G21 G54\nG0 X10\nM30\n")
            .expect_err("server drop must halt stream");
        assert_eq!(streamer2.state(), StreamState::Disconnected);
        assert!(err.to_string().contains("G20/G21"), "{err}");

        let sent = server.join().unwrap();
        assert_eq!(sent.len(), 4);
    }
}
