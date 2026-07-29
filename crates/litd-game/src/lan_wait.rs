//! Monotonic real-socket stall/resume telemetry for #85 lockstep reads.

use std::{
    io::ErrorKind,
    net::TcpStream,
    time::{Duration, Instant},
};

use crate::{
    lan_error::{LanError, io_err},
    lan_protocol::{LanMessage, is_disconnect, is_timeout, read_frame},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LanWaitEventKind {
    StallDetected,
    Resumed,
}

impl LanWaitEventKind {
    pub(crate) const fn code(self) -> &'static str {
        match self {
            Self::StallDetected => "LAN_STALL_DETECTED",
            Self::Resumed => "LAN_RESUMED",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LanWaitEvent {
    pub kind: LanWaitEventKind,
    pub role: &'static str,
    pub tick: u64,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Copy)]
struct WaitConfig {
    grace: Duration,
    detect_after: Duration,
    poll: Duration,
}

impl WaitConfig {
    fn production(grace_ms: u64) -> Self {
        let grace_ms = grace_ms.max(1);
        let detect_ms = (grace_ms / 4).clamp(50, 1_000).min(grace_ms);
        let poll_ms = (detect_ms / 4).clamp(10, 100).min(grace_ms);
        Self {
            grace: Duration::from_millis(grace_ms),
            detect_after: Duration::from_millis(detect_ms),
            poll: Duration::from_millis(poll_ms),
        }
    }
}

pub(crate) fn read_with_grace(
    stream: &mut TcpStream,
    grace_ms: u64,
    tick: u64,
    role: &'static str,
) -> Result<LanMessage, LanError> {
    read_with_observer(
        stream,
        tick,
        role,
        WaitConfig::production(grace_ms),
        |event| {
            println!(
                "{} role={} tick={} elapsed_ms={}",
                event.kind.code(),
                event.role,
                event.tick,
                event.elapsed_ms
            );
        },
    )
}

fn read_with_observer(
    stream: &mut TcpStream,
    tick: u64,
    role: &'static str,
    config: WaitConfig,
    mut observe: impl FnMut(LanWaitEvent),
) -> Result<LanMessage, LanError> {
    let started = Instant::now();
    let mut stall_detected = false;
    let mut probe = [0_u8; 1];
    loop {
        let elapsed = started.elapsed();
        if elapsed >= config.grace {
            return Err(stall_timeout(tick, config.grace, elapsed));
        }
        let remaining = config.grace.saturating_sub(elapsed);
        stream
            .set_read_timeout(Some(
                config.poll.min(remaining).max(Duration::from_millis(1)),
            ))
            .map_err(|error| io_err("stall.poll_timeout", error))?;
        match stream.peek(&mut probe) {
            Ok(0) => {
                return Err(LanError::Disconnected {
                    tick,
                    elapsed_ms: duration_ms(started.elapsed()),
                });
            }
            Ok(_) => {
                let elapsed = started.elapsed();
                let remaining = config
                    .grace
                    .saturating_sub(elapsed)
                    .max(Duration::from_millis(1));
                stream
                    .set_read_timeout(Some(remaining))
                    .map_err(|error| io_err("stall.frame_timeout", error))?;
                return match read_frame(stream) {
                    Ok(message) => {
                        if stall_detected {
                            observe(LanWaitEvent {
                                kind: LanWaitEventKind::Resumed,
                                role,
                                tick,
                                elapsed_ms: duration_ms(started.elapsed()),
                            });
                        }
                        Ok(message)
                    }
                    Err(error) if is_timeout(&error) => {
                        Err(stall_timeout(tick, config.grace, started.elapsed()))
                    }
                    Err(error) if is_disconnect(&error) => Err(LanError::Disconnected {
                        tick,
                        elapsed_ms: duration_ms(started.elapsed()),
                    }),
                    Err(error) => Err(error),
                };
            }
            Err(error) if matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => {
                let elapsed = started.elapsed();
                if !stall_detected && elapsed >= config.detect_after {
                    stall_detected = true;
                    observe(LanWaitEvent {
                        kind: LanWaitEventKind::StallDetected,
                        role,
                        tick,
                        elapsed_ms: duration_ms(elapsed),
                    });
                }
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::UnexpectedEof
                        | ErrorKind::ConnectionAborted
                        | ErrorKind::ConnectionReset
                        | ErrorKind::NotConnected
                        | ErrorKind::BrokenPipe
                ) =>
            {
                return Err(LanError::Disconnected {
                    tick,
                    elapsed_ms: duration_ms(started.elapsed()),
                });
            }
            Err(error) => return Err(io_err("stall.peek", error)),
        }
    }
}

fn stall_timeout(tick: u64, grace: Duration, elapsed: Duration) -> LanError {
    LanError::StallTimeout {
        tick,
        grace_ms: duration_ms(grace),
        elapsed_ms: duration_ms(elapsed),
    }
}

fn duration_ms(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use std::{
        net::{Ipv4Addr, SocketAddr, TcpListener},
        thread,
    };

    use super::*;
    use crate::lan_protocol::write_frame;

    #[test]
    fn delayed_real_peer_emits_detected_then_resumed_without_changing_tick() {
        let (mut reader, mut writer) = socket_pair();
        let sender = thread::spawn(move || {
            thread::sleep(Duration::from_millis(80));
            write_frame(&mut writer, &LanMessage::Ready).expect("write delayed frame");
        });
        let mut events = Vec::new();

        let message = read_with_observer(&mut reader, 17, "host", test_config(500), |event| {
            events.push(event)
        })
        .expect("delayed peer resumes");
        sender.join().expect("sender");

        assert_eq!(message, LanMessage::Ready);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].kind, LanWaitEventKind::StallDetected);
        assert_eq!(events[1].kind, LanWaitEventKind::Resumed);
        assert!(events.iter().all(|event| event.tick == 17));
        assert!(events[1].elapsed_ms >= events[0].elapsed_ms);
    }

    #[test]
    fn hard_close_is_disconnected_not_stall_timeout() {
        let (mut reader, writer) = socket_pair();
        drop(writer);

        let error =
            read_with_observer(&mut reader, 23, "host", test_config(200), |_| {}).unwrap_err();

        assert!(matches!(error, LanError::Disconnected { tick: 23, .. }));
        assert_eq!(error.code(), "LITD_LAN_DISCONNECTED");
    }

    #[test]
    fn connected_silent_peer_expires_the_grace_window_typed() {
        let (mut reader, _writer) = socket_pair();

        let error =
            read_with_observer(&mut reader, 29, "host", test_config(50), |_| {}).unwrap_err();

        assert!(matches!(
            error,
            LanError::StallTimeout {
                tick: 29,
                grace_ms: 50,
                elapsed_ms,
            } if elapsed_ms >= 50
        ));
        assert_eq!(error.code(), "LITD_LAN_STALL_TIMEOUT");
    }

    fn test_config(grace_ms: u64) -> WaitConfig {
        WaitConfig {
            grace: Duration::from_millis(grace_ms),
            detect_after: Duration::from_millis(20),
            poll: Duration::from_millis(5),
        }
    }

    fn socket_pair() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).expect("bind");
        let addr = listener.local_addr().expect("address");
        let writer = TcpStream::connect(addr).expect("connect");
        let (reader, _) = listener.accept().expect("accept");
        reader.set_nodelay(true).expect("reader nodelay");
        writer.set_nodelay(true).expect("writer nodelay");
        (reader, writer)
    }
}
