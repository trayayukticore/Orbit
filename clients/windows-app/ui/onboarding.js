(function () {
  "use strict";
  const ui = window.OrbitUI || window.FreefallUI;
  let state = null;

  const STEP_META = {
    agent: { title: "Welcome to Orbit", subtitle: "Control your desktop with your voice. Pick a model or try Demo offline.", primary: "Get Started" },
    share: { title: "What Orbit shares", subtitle: "Read once before any frame leaves this PC.", primary: "I understand" },
    permissions: { title: "Check safety and capture", subtitle: "Verify your emergency stop and local capture before running tasks.", primary: "Continue" },
    voice: { title: "Talk when you want", subtitle: "Hold your talk shortcut from any app.", primary: "Continue" },
    practice: { title: "Ready check", subtitle: "Verify local screen capture and brain runtime before starting.", primary: "Done" }
  };
  const ORDER = ["agent", "share", "permissions", "voice", "practice"];

  function render(s) {
    state = s;
    const step = s.step || "agent";
    const idx = ORDER.indexOf(step) + 1;
    ui.byId("ob-progress").textContent = "Step " + idx + " of " + ORDER.length;
    const meta = STEP_META[step] || STEP_META.agent;
    ui.byId("ob-title").textContent = meta.title;
    ui.byId("ob-subtitle").textContent = meta.subtitle;
    ui.byId("ob-primary").textContent = meta.primary;

    ORDER.forEach(function (k) {
      ui.byId("step-" + k).classList.toggle("hidden", k !== step);
    });

    ui.byId("ob-back").classList.toggle("hidden", !s.can_back);
    ui.byId("ob-skip").classList.toggle("hidden", !s.can_skip);
    ui.byId("ob-primary").disabled = !s.can_primary;

    const provSel = ui.byId("ob-provider");
    provSel.innerHTML = "";
    (s.providers || []).forEach(function (p) {
      if (!p.hidden) provSel.appendChild(ui.el("option", { value: p.name, text: p.name }));
    });
    provSel.value = s.provider;
    ui.byId("ob-key-note").textContent = s.key_note || "";

    const diag = s.api_diag || {};
    const apiBadge = ui.byId("ob-api-badge");
    const apiStatus = ui.byId("ob-api-status");
    if (apiBadge && apiStatus) {
      const apiState = diag.state || "NOT_CONFIGURED";
      apiBadge.textContent = apiState.replace(/_/g, " ");
      apiBadge.className = "badge " + (
        apiState === "READY" || apiState === "AUTHENTICATED" || apiState === "MODEL_AVAILABLE"
          ? "badge-ready"
          : apiState === "CHECKING"
            ? "badge-info"
            : (apiState === "INVALID_KEY" || apiState === "ACCESS_DENIED" || apiState === "MODEL_UNAVAILABLE" || apiState === "QUOTA_EXCEEDED")
              ? "badge-error"
              : "badge-warn"
      );
      apiStatus.textContent = diag.detail || diag.title || "";
    }

    ui.byId("ob-disclosure").textContent = s.disclosure_text || "";
    const isApp = s.capture_mode === "app";
    ui.byId("ob-private-row").classList.toggle("hidden", !isApp);
    ui.byId("ob-toggle-private").textContent = isApp ? "Share the whole screen" : "Use Private mode instead";
    const appSel = ui.byId("ob-private-app");
    appSel.innerHTML = "<option value=''>Pick an app</option>";
    (s.running_apps || []).forEach(function (name) {
      appSel.appendChild(ui.el("option", { value: name, text: name }));
    });
    appSel.value = s.private_app || "";

    ui.byId("perm-esc-badge").textContent = s.esc_tested ? "Passed" : "Waiting";
    ui.byId("perm-cap-state").textContent = s.capture_check_note || "Grabs one frame locally (nothing is sent).";
    const driveChk = ui.byId("ob-drive-consent");
    if (driveChk) driveChk.checked = !!s.drive_consent;
    ui.byId("ob-talk-keycap").textContent = s.talk_shortcut || "Ctrl+Space";
    ui.byId("ob-voice-on").checked = !!s.voice_on;
    ui.byId("guide-stage-text").textContent = s.practice_note || "Runs a real local check of screen capture and your bundled Python brain runtime.";
  }

  ui.onMessage(function (msg) {
    if (msg.type === "onboarding_data") render(msg.data);
  });

  ui.byId("ob-provider").addEventListener("change", function (e) {
    ui.post("update_settings", { provider: e.target.value, reset_default_model: true });
  });
  ui.byId("ob-save-key").addEventListener("click", function () {
    const val = ui.byId("ob-key").value.trim();
    if (!val || !state) return;
    ui.post("save_key", { provider: state.provider, key: val, force: false });
    ui.byId("ob-key").value = "";
  });
  const demoBtn = ui.byId("ob-try-demo");
  if (demoBtn) {
    demoBtn.addEventListener("click", function () {
      ui.post("update_settings", { provider: "Demo", reset_default_model: true });
      ui.post("onboarding_action", { action: "primary" });
    });
  }
  ui.byId("ob-toggle-private").addEventListener("click", function () {
    const next = state && state.capture_mode === "app" ? "screen" : "app";
    ui.post("set_privacy", { capture_mode: next, private_app: state ? state.private_app : "" });
  });
  ui.byId("ob-private-app").addEventListener("change", function (e) {
    ui.post("set_privacy", { capture_mode: "app", private_app: e.target.value });
  });
  ui.byId("btn-open-mic-settings").addEventListener("click", function () { ui.post("open_mic_settings", {}); });
  ui.byId("btn-test-capture").addEventListener("click", function () { ui.post("test_capture", {}); });
  const driveChk = ui.byId("ob-drive-consent");
  if (driveChk) {
    driveChk.addEventListener("change", function (e) { ui.post("update_settings", { drive_consent: !!e.target.checked }); });
  }
  ui.byId("ob-voice-on").addEventListener("change", function (e) { ui.post("update_settings", { voice_on: e.target.checked }); });
  ui.byId("btn-run-guide").addEventListener("click", function () { ui.post("run_onboarding_practice", {}); });

  ui.byId("ob-back").addEventListener("click", function () { ui.post("onboarding_action", { action: "back" }); });
  ui.byId("ob-skip").addEventListener("click", function () { ui.post("onboarding_action", { action: "skip" }); });
  ui.byId("ob-primary").addEventListener("click", function () { ui.post("onboarding_action", { action: "primary" }); });
})();
