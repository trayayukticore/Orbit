//! P7 Hardening: deterministic fuzz/property tests across line, draw, protocol,
//! and WebView2 IPC parsers + multi-cycle task-loop soak test & secret redaction audit.

use freefall_client_core::lines;
use freefall_client_core::plan::Mapping;
use freefall_client_core::protocol::BrainEvent;
use freefall_ui_core::arbiter_ext::{ExtendedArbiter, PointerTolerance};
use freefall_ui_core::buddy::{BuddyModel, BuddyOutput, BuddyState};
use freefall_ui_core::draw::{DrawParseResult, parse_draw_line};
use freefall_ui_core::flight::Point;
use freefall_ui_core::gate::FrameGate;
use freefall_ui_core::settings::brain_launch;
use freefall_windows_app::draw_controller::{DrawController, DrawOutcome};
use freefall_windows_app::hotkeys::{EscLivenessGuard, LivenessAction};
use freefall_windows_app::ipc::{MAX_IPC_BYTES, parse_message};

struct XorShift64(u64);
impl XorShift64 {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn fuzz_ascii(&mut self, max_len: usize) -> String {
        let len = (self.next() as usize) % (max_len + 1);
        let mut s = String::with_capacity(len);
        for _ in 0..len {
            let b = (self.next() % 128) as u8;
            s.push(b as char);
        }
        s
    }
}

#[test]
fn fuzz_parsers_never_panic_on_adversarial_and_random_inputs() {
    let mut rng = XorShift64(0xDEAD_BEEF_CAFE_BABE);
    let corpus = [
        "",
        "   \r\n\t ",
        "click -9999999999999999 9999999999999999",
        "type #1 \"enter your password and pin\"",
        "box 0 0 100 100 \"Enter 2FA code please\"",
        "answer \"See [link](https://evil.example) and <javascript:alert(1)>\"",
        "pen +10,+20 +30,-40 ".repeat(40).leak(),
        "\0\x01\x1b[31m\x7f",
        "{\"v\":2,\"type\":\"ask\",\"id\":\"1\",\"data\":{\"text\":\"hi\"}}",
        "{\"v\":1,\"type\":\"exec\",\"id\":\"1\",\"data\":{}}",
        "{\"v\":1,\"type\":\"ask\",\"id\":\"\",\"data\":{\"text\":\"hi\"}}",
        "{\"v\":1,\"type\":\"ask\",\"id\":\"1\",\"data\":{\"text\":123}}",
    ];

    for sample in corpus {
        let _ = lines::parse(sample);
        let res = parse_draw_line(sample, Some(1280), Some(720), |x, y| {
            (0..1280).contains(&x) && (0..720).contains(&y)
        });
        assert!(
            !matches!(res, DrawParseResult::Command(freefall_ui_core::draw::DrawCommand::Draw(ref s)) if s.text.as_deref().unwrap_or("").to_ascii_lowercase().contains("password"))
        );
        let _ = parse_message(sample);
        let _ = BrainEvent::parse(sample);
    }

    // 5,000 pseudorandom parser invocations across line, draw, IPC, and BrainEvent.
    for _ in 0..5_000 {
        let s = rng.fuzz_ascii(240);
        let _ = lines::parse(&s);
        let _ = parse_draw_line(&s, Some(1280), Some(720), |x, y| {
            (0..1280).contains(&x) && (0..720).contains(&y)
        });
        let _ = parse_message(&s);
        let _ = BrainEvent::parse(&s);
    }

    // Oversized IPC envelope must always reject cleanly.
    let huge = format!(
        r#"{{"v":1,"type":"ask","id":"1","data":{{"text":"{}"}}}}"#,
        "a".repeat(MAX_IPC_BYTES + 128)
    );
    assert!(parse_message(&huge).is_err());
}

#[test]
fn secret_redaction_strips_api_keys_from_error_messages() {
    let errors = [
        "OpenAI 401: Incorrect API key provided: sk-TEST-DO-NOT-USE-1234567890abcdef",
        "Anthropic error x-api-key: sk-ant-api03-TESTDO_NOT_USE_SECRET_KEY",
        "Google GenerativeAI key=AIzaSyTESTDONOTUSE0123456789abcdef error",
    ];
    for raw in errors {
        let clean = brain_launch::redact(raw, &[]);
        assert!(!clean.contains("sk-TEST"), "leaked key in: {clean}");
        assert!(!clean.contains("sk-ant"), "leaked anthropic key in: {clean}");
        assert!(!clean.contains("AIzaSy"), "leaked gemini key in: {clean}");
    }
}

#[test]
fn soak_task_loop_preserves_bounds_and_safety_invariants() {
    let mut buddy = BuddyModel::default();
    let mut draws = DrawController::new();
    let arbiter = ExtendedArbiter::new(PointerTolerance::Assistive);
    let mut liveness = EscLivenessGuard::default();
    let mut gate = FrameGate::default();
    let frame = vec![128u8; 1280 * 720 * 4];
    let mapping = Mapping {
        region: [0.0, 0.0, 1280.0, 720.0],
        frame: [1280, 720],
    };

    for cycle in 0..1_000u32 {
        let t = (cycle as f64) * 0.5;
        let _ = gate.gate_frame(&frame, 1280, 720, 1280 * 4, t, Some(t - 1.0));

        buddy.set_state(BuddyState::Working, Some(format!("Step {cycle}")), t);
        buddy.fly(
            Point::new(((cycle * 37) % 1200) as f64, ((cycle * 23) % 700) as f64),
            t,
            true,
        );
        let out = buddy.advance(Point::new(100.0, 100.0), t + 0.016);
        let _ = out;

        let line = format!(
            "box {} {} 60 40 @b_{}",
            (cycle * 13) % 900,
            (cycle * 7) % 500,
            cycle % 40
        );
        match draws.handle_command(&format!("c_{cycle}"), &line, Some(mapping), None, t, None) {
            DrawOutcome::Updated { .. } => {}
            DrawOutcome::Rejected(e) => panic!("unexpected reject at {cycle}: {e}"),
        }
        assert!(
            draws.board.items.len() <= 24,
            "draw board grew unboundedly: {}",
            draws.board.items.len()
        );

        if cycle % 10 == 0 {
            let outs = buddy.request_confirm("k", "Send message", 3.0, t);
            assert!(!outs.is_empty());
            // Leaving Waiting (simulating Esc / pause) must always deny pending confirm.
            let deny_out = buddy.set_state(BuddyState::Paused, None, t + 0.1);
            assert!(deny_out.contains(&BuddyOutput::ConfirmResolved {
                id: "k".into(),
                approved: false,
            }));
            assert!(buddy.confirm.is_none());
        }

        liveness.on_raw_esc(t);
        liveness.on_hook_esc(t + 0.01);
        assert_eq!(liveness.check(t + 0.06), LivenessAction::Ok);
        let _ = arbiter.stopped();
    }

    let _ = draws.clear();
    assert!(draws.board.items.is_empty());
}
