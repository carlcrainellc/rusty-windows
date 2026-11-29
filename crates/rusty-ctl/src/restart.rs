//! `rusty-ctl restart`: a clean stop and start of the RustySessionRouter service.
//!
//! The service manager does the work, so the service puts routes and DNS back on stop exactly as
//! it always does. The logic lives here against a small trait so it can be tested without Windows.

use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Stopped,
    StopPending,
    StartPending,
    Running,
    Other,
}

pub trait Svc {
    fn state(&mut self) -> Result<State, String>;
    /// Ask the service to stop (no waiting).
    fn stop(&mut self) -> Result<(), String>;
    /// Ask the service to start (no waiting).
    fn start(&mut self) -> Result<(), String>;
}

pub struct Limits {
    pub stop: Duration,
    pub start: Duration,
    pub healthy: Duration,
    pub poll: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            stop: Duration::from_secs(60),
            start: Duration::from_secs(30),
            healthy: Duration::from_secs(60),
            poll: Duration::from_millis(500),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Report {
    /// The service was running (or stopping) when we began.
    pub was_running: bool,
    /// How long the router took to answer after the service started.
    pub healthy_after: Duration,
}

/// Stops the service if it is running, starts it, and waits until `healthy` says the router
/// answers. `sleep` and `now` are injected so tests don't wait.
pub fn restart(
    svc: &mut dyn Svc,
    healthy: &mut dyn FnMut() -> bool,
    limits: &Limits,
    sleep: &mut dyn FnMut(Duration),
    now: &mut dyn FnMut() -> Instant,
) -> Result<Report, String> {
    let first = svc.state()?;
    let was_running = first != State::Stopped;
    if first != State::Stopped {
        if first != State::StopPending {
            if let Err(e) = svc.stop() {
                // It may have stopped by itself between the query and the stop.
                if svc.state()? != State::Stopped && svc.state()? != State::StopPending {
                    return Err(format!("couldn't stop RustySessionRouter: {e}"));
                }
            }
        }
        wait_for(svc, State::Stopped, limits.stop, limits.poll, sleep, now).map_err(|last| {
            format!(
                "RustySessionRouter is still stopping after {} s (last state: {last:?}); check rusty-service.log",
                limits.stop.as_secs()
            )
        })?;
    }
    svc.start()
        .map_err(|e| format!("couldn't start RustySessionRouter: {e}"))?;
    wait_for(svc, State::Running, limits.start, limits.poll, sleep, now).map_err(|last| {
        format!(
            "RustySessionRouter didn't start within {} s (last state: {last:?}); check rusty-service.log",
            limits.start.as_secs()
        )
    })?;
    let t0 = now();
    let deadline = t0 + limits.healthy;
    loop {
        if healthy() {
            return Ok(Report {
                was_running,
                healthy_after: now().saturating_duration_since(t0),
            });
        }
        if now() >= deadline {
            return Err(format!(
                "the service is running but the router didn't answer within {} s; check session-router.log",
                limits.healthy.as_secs()
            ));
        }
        sleep(limits.poll);
        // The service restarts a crashed router; if it gave up, say so instead of waiting out the clock.
        if svc.state()? == State::Stopped {
            return Err(
                "RustySessionRouter stopped again while starting; check rusty-service.log".into(),
            );
        }
    }
}

/// What to tell the user afterwards. Starting a service that was already stopped isn't a restart,
/// and nothing was put back because nothing was running.
pub fn summary(rep: &Report) -> String {
    let secs = rep.healthy_after.as_secs_f32();
    if rep.was_running {
        format!(
            "RustySessionRouter restarted; the router answered after {secs:.1} s. Network settings were put back at the stop; map an exit again if you had one."
        )
    } else {
        format!(
            "RustySessionRouter wasn't running, so it was started; the router answered after {secs:.1} s."
        )
    }
}

fn wait_for(
    svc: &mut dyn Svc,
    want: State,
    limit: Duration,
    poll: Duration,
    sleep: &mut dyn FnMut(Duration),
    now: &mut dyn FnMut() -> Instant,
) -> Result<(), State> {
    let deadline = now() + limit;
    loop {
        let s = svc.state().unwrap_or(State::Other);
        if s == want {
            return Ok(());
        }
        if now() >= deadline {
            return Err(s);
        }
        sleep(poll);
    }
}

/// Words for a service-manager "access denied" that tell a normal user what to do.
pub fn denied_hint(os_error: Option<i32>) -> Option<&'static str> {
    match os_error {
        Some(5) => Some(
            "this account isn't allowed to control the router service. Only administrators and \
             the account that installed Rusty may. Run this from an administrator window, or ask \
             an administrator to run: rusty-service.exe grant-user-control --user YOUR-NAME",
        ),
        Some(1060) => Some("the RustySessionRouter service isn't installed; run rusty-setup.exe"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// A service that follows a script of states, one per `state()` call after an action.
    struct Fake {
        log: Rc<RefCell<Vec<&'static str>>>,
        state: State,
        stop_takes: u32,  // state() calls spent in StopPending
        start_takes: u32, // state() calls spent in StartPending
        counter: u32,
        fail_stop: bool,
        fail_start: bool,
        stuck_stopping: bool,
        dies_after_start: bool,
    }
    impl Fake {
        fn new(state: State) -> (Self, Rc<RefCell<Vec<&'static str>>>) {
            let log = Rc::new(RefCell::new(vec![]));
            (
                Fake {
                    log: log.clone(),
                    state,
                    stop_takes: 2,
                    start_takes: 1,
                    counter: 0,
                    fail_stop: false,
                    fail_start: false,
                    stuck_stopping: false,
                    dies_after_start: false,
                },
                log,
            )
        }
    }
    impl Svc for Fake {
        fn state(&mut self) -> Result<State, String> {
            match self.state {
                State::StopPending if !self.stuck_stopping => {
                    self.counter += 1;
                    if self.counter > self.stop_takes {
                        self.state = State::Stopped;
                    }
                }
                State::StartPending => {
                    self.counter += 1;
                    if self.counter > self.start_takes {
                        self.state = if self.dies_after_start {
                            State::Stopped
                        } else {
                            State::Running
                        };
                    }
                }
                _ => {}
            }
            Ok(self.state)
        }
        fn stop(&mut self) -> Result<(), String> {
            self.log.borrow_mut().push("stop");
            if self.fail_stop {
                return Err("access denied".into());
            }
            self.state = State::StopPending;
            self.counter = 0;
            Ok(())
        }
        fn start(&mut self) -> Result<(), String> {
            self.log.borrow_mut().push("start");
            if self.fail_start {
                return Err("access denied".into());
            }
            self.state = State::StartPending;
            self.counter = 0;
            Ok(())
        }
    }

    fn run(f: &mut Fake, healthy_after_calls: u32) -> Result<Report, String> {
        let t = RefCell::new(Instant::now());
        let calls = RefCell::new(0u32);
        let mut healthy = || {
            *calls.borrow_mut() += 1;
            *calls.borrow() > healthy_after_calls
        };
        let mut sleep = |d: Duration| *t.borrow_mut() += d;
        let mut now = || *t.borrow();
        restart(f, &mut healthy, &Limits::default(), &mut sleep, &mut now)
    }

    #[test]
    fn running_service_is_stopped_then_started_then_waits_for_the_router() {
        let (mut f, log) = Fake::new(State::Running);
        let r = run(&mut f, 3).unwrap();
        assert!(r.was_running);
        assert_eq!(*log.borrow(), vec!["stop", "start"]);
        assert!(r.healthy_after >= Duration::from_millis(1500));
        assert_eq!(f.state, State::Running);
    }

    #[test]
    fn stopped_service_is_just_started() {
        let (mut f, log) = Fake::new(State::Stopped);
        let r = run(&mut f, 0).unwrap();
        assert!(!r.was_running);
        assert_eq!(*log.borrow(), vec!["start"]);
    }

    #[test]
    fn already_stopping_is_waited_for_not_stopped_twice() {
        let (mut f, log) = Fake::new(State::StopPending);
        run(&mut f, 0).unwrap();
        assert_eq!(*log.borrow(), vec!["start"]);
    }

    #[test]
    fn never_starts_before_the_stop_finished() {
        let (mut f, log) = Fake::new(State::Running);
        f.stuck_stopping = true;
        f.state = State::Running;
        let e = run(&mut f, 0).unwrap_err();
        assert!(e.contains("still stopping"), "{e}");
        assert_eq!(
            *log.borrow(),
            vec!["stop"],
            "must not start while the old one is still going"
        );
    }

    #[test]
    fn stop_refused_is_reported_and_nothing_is_started() {
        let (mut f, log) = Fake::new(State::Running);
        f.fail_stop = true;
        let e = run(&mut f, 0).unwrap_err();
        assert!(e.contains("couldn't stop"), "{e}");
        assert_eq!(*log.borrow(), vec!["stop"]);
    }

    #[test]
    fn start_refused_is_reported() {
        let (mut f, _log) = Fake::new(State::Stopped);
        f.fail_start = true;
        assert!(run(&mut f, 0).unwrap_err().contains("couldn't start"));
    }

    #[test]
    fn router_that_never_answers_times_out_with_a_clear_message() {
        let (mut f, _l) = Fake::new(State::Running);
        let e = run(&mut f, u32::MAX).unwrap_err();
        assert!(e.contains("didn't answer"), "{e}");
    }

    /// Reports Stopped again once the service has been seen Running a few times.
    struct Dies(Fake, u32);
    impl Svc for Dies {
        fn state(&mut self) -> Result<State, String> {
            let s = self.0.state()?;
            if s == State::Running {
                self.1 += 1;
                if self.1 > 2 {
                    return Ok(State::Stopped);
                }
            }
            Ok(s)
        }
        fn stop(&mut self) -> Result<(), String> {
            self.0.stop()
        }
        fn start(&mut self) -> Result<(), String> {
            self.0.start()
        }
    }

    #[test]
    fn service_that_dies_while_starting_is_not_waited_out() {
        let (mut f, _l) = Fake::new(State::Stopped);
        f.start_takes = 0;
        let t = RefCell::new(Instant::now());
        let mut healthy = || false;
        let mut sleep = |d: Duration| *t.borrow_mut() += d;
        let mut now = || *t.borrow();
        let mut d = Dies(f, 0);
        let e = restart(
            &mut d,
            &mut healthy,
            &Limits::default(),
            &mut sleep,
            &mut now,
        )
        .unwrap_err();
        assert!(e.contains("stopped again"), "{e}");
    }

    #[test]
    fn denied_hint_speaks_plainly() {
        assert!(denied_hint(Some(5)).unwrap().contains("administrator"));
        assert!(denied_hint(Some(1060)).unwrap().contains("isn't installed"));
        assert!(denied_hint(Some(2)).is_none());
    }

    #[test]
    fn summary_says_restarted_only_when_it_was_running() {
        let d = Duration::from_millis(1500);
        let r = summary(&Report {
            was_running: true,
            healthy_after: d,
        });
        assert!(r.contains("restarted") && r.contains("1.5 s"), "{r}");
        let s = summary(&Report {
            was_running: false,
            healthy_after: d,
        });
        assert!(
            !s.contains("restarted") && s.contains("wasn't running, so it was started"),
            "{s}"
        );
        assert!(!s.contains("put back"), "{s}");
    }
}
