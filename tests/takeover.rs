//! The user takes over while the controls are read before some keys.

use spacelaunch_client_core::backend::{Accessibility, AxAction};
use spacelaunch_client_core::privacy::{AxNode, TargetBinding};
use spacelaunch_client_core::protocol::*;
use spacelaunch_client_core::runner::FAKE_TARGET;
use spacelaunch_client_core::safety::{UserEvent, UserEventKind};
use spacelaunch_client_core::session::*;
use spacelaunch_client_core::{fakes, transport::*};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
    time::Duration,
};
struct T(Rc<RefCell<VecDeque<String>>>);
impl Transport for T {
    fn send_text(&mut self, _: String) -> Result<(), String> {
        Ok(())
    }
    fn send_binary(&mut self, _: Vec<u8>) -> Result<(), String> {
        Ok(())
    }
    fn recv(&mut self, _: Duration) -> Result<Option<Incoming>, String> {
        Ok(self.0.borrow_mut().pop_front().map(Incoming::Text))
    }
}
struct A(Box<dyn Accessibility>, Rc<Cell<bool>>, Rc<RefCell<Vec<UserEvent>>>);
impl Accessibility for A {
    fn tree(&mut self, t: TargetBinding, r: [f64; 4], f: [u32; 2]) -> Result<Vec<AxNode>, String> {
        if self.1.replace(false) {
            self.2.borrow_mut().push(UserEvent {
                kind: UserEventKind::MouseDown,
                tag: 0,
                t: 1.0,
            });
        }
        self.0.tree(t, r, f)
    }
    fn act(&mut self, t: TargetBinding, e: &AxElement, a: &AxAction) -> Result<&'static str, String> {
        self.0.act(t, e, a)
    }
}
#[test]
fn what_is_called_failed_was_not_sent() {
    let (mut b, f) = fakes::backends(Some(FAKE_TARGET));
    let (at, ev): (Rc<Cell<bool>>, Rc<RefCell<Vec<UserEvent>>>) = Default::default();
    b.ax = Box::new(A(b.ax, at.clone(), ev.clone()));
    let mut cfg = ClientConfig::new("x");
    cfg.mode = Mode::Drive;
    cfg.drive_consent = true;
    cfg.scope = spacelaunch_client_core::privacy::CaptureScope::Private {
        display: 1,
        binding: FAKE_TARGET,
        name: "fake".into(),
    };
    let q: Rc<RefCell<VecDeque<String>>> = Rc::default();
    let mut c = Client::new(cfg, T(q.clone()), b);
    c.set_user_monitor(Box::new(move || ev.borrow_mut().drain(..).collect()));
    c.capture_once().unwrap();
    at.set(true);
    q.borrow_mut().push_back(
        r#"{"type":"input.commands","ts":0.0,"data":{"cmds":[{"cmd_id":"c1","line":"type \"hi\"","frame_seq":1}]}}"#
            .replace("input.commands", ev::COMMANDS),
    );
    c.pump(Duration::ZERO).unwrap();
    let r: Vec<_> = c.results.iter().map(|r| (r.ok, r.error.clone())).collect();
    assert!(!r.is_empty() && r.iter().all(|r| !r.0), "{r:?}");
    assert!(f.posted.borrow().is_empty(), "called failed, but sent");
}
