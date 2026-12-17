(function () {
  "use strict";
  const ui = window.FreefallUI;
  let state = null;
  let lastStep = null;

  const META = {
    "fr-permissions": {
      label: "Step 1 of 3 · Permissions",
      title: "Let Orbit see and hear",
      subtitle: "Orbit checks your microphone and screen live, then you choose what it may share and control. Nothing leaves this PC yet.",
      primary: "Continue"
    },
    "fr-api": {
      label: "Step 2 of 3 · API setup",
      title: "Connect your AI model",
      subtitle: "OpenRouter with a free vision model is ready to go. Paste your key, test the connection for real, then save to start the brain.",
      primary: "Continue"
    },
    "fr-connected": {
      label: "Step 3 of 3 · Connected",
      title: "Almost there",
      subtitle: "Orbit is starting its brain and asking your model for a real reply. When the ticks land, you are ready.",
      primary: "Start using Orbit"
    }
  };
  const GLYPH = { ok: "✓", warn: "!", failed: "✕", checking: "◌", pending: "•" };

  function setTick(id, rowId, stateName) {
    const tick = ui.byId(id);
    tick.dataset.state = stateName || "pending";
    tick.querySelector(".tick-glyph").textContent = GLYPH[stateName] || "•";
    if (rowId) ui.byId(rowId).dataset.state = stateName || "pending";
  }

  function render(s) {
    state = s;
    const step = s.step || "fr-permissions";
    const meta = META[step] || META["fr-permissions"];
    ui.byId("ob-progress-label").textContent = meta.label;
    ui.byId("ob-title").textContent = meta.title;
    ui.byId("ob-subtitle").textContent = meta.subtitle;
    ui.byId("ob-primary").textContent =
      step === "fr-connected" && !s.can_primary && s.can_start_anyway
        ? "Start anyway"
        : meta.primary;
    ui.byId("ob-primary").disabled = !(s.can_primary || s.can_start_anyway);
    ui.byId("ob-back").classList.toggle("hidden", !s.can_back);
    for (let i = 1; i <= 3; i++) {
      ui.byId("prog-" + i).classList.toggle("done", i <= (s.step_number || 1));
    }
    ["fr-permissions", "fr-api", "fr-connected"].forEach(function (k) {
      const el = ui.byId("step-" + k);
      const show = k === step;
      el.classList.toggle("hidden", !show);
      if (show && lastStep !== step) {
        el.classList.remove("rise");
        void el.offsetWidth;
        el.classList.add("rise");
      }
    });
    lastStep = step;

    // Step 1
    setTick("tick-mic", "row-mic", s.mic_state);
    ui.byId("perm-mic-state").textContent = s.mic_note || "Checking…";
    ui.byId("mic-actions").classList.toggle(
      "hidden", !(s.mic_state === "failed" || s.mic_state === "warn"));
    setTick("tick-capture", "row-capture", s.capture_state);
    ui.byId("perm-cap-state").textContent =
      s.capture_check_note ||
      "Windows shows a yellow border around the shared screen while Orbit works. There is no extra Windows prompt to approve.";
    ui.byId("ob-disclosure").textContent = s.disclosure_text || "";
    const isApp = s.capture_mode === "app";
    ui.byId("ob-private-row").classList.toggle("hidden", !isApp);
    ui.byId("ob-toggle-private").textContent =
      isApp ? "Share the whole screen" : "Use Private mode instead";
    const appSel = ui.byId("ob-private-app");
    if (document.activeElement !== appSel) {
      appSel.innerHTML = "<option value=''>Pick an app</option>";
      (s.running_apps || []).forEach(function (name) {
        appSel.appendChild(ui.el("option", { value: name, text: name }));
      });
      appSel.value = s.private_app || "";
    }
    ui.byId("chk-share").checked = !!s.share_consent;
    ui.byId("chk-desktop").checked = !!s.desktop_control;
    setTick("tick-esc", null, s.esc_tested ? "ok" : "pending");
    ui.byId("perm-esc-state").textContent = s.esc_tested
      ? "Emergency stop works. Esc twice stops Orbit instantly."
      : "Test your emergency stop: press Esc twice within 1 second.";

    // Step 2 (never clobber what the user is typing)
    const provSel = ui.byId("ob-provider");
    if (document.activeElement !== provSel) {
      provSel.innerHTML = "";
      (s.providers || []).forEach(function (p) {
        if (!p.hidden) provSel.appendChild(ui.el("option", { value: p.name, text: p.name }));
      });
      provSel.value = s.provider;
    }
    const modelInput = ui.byId("ob-model");
    if (document.activeElement !== modelInput) modelInput.value = s.model || "";
    ui.byId("ob-key-wrap").classList.toggle("hidden", !s.needs_key);
    ui.byId("ob-key-note").textContent = s.key_note || "";
    ui.byId("ob-key").placeholder = s.key_saved ? "Saved key on file — paste to replace" : "Paste your key";
    const note = ui.byId("ob-api-note");
    if (s.api_note) {
      note.classList.remove("hidden");
      note.textContent = s.api_note;
      note.dataset.kind = s.api_checking ? "" : s.api_ok ? "ok" : "error";
    } else {
      note.classList.add("hidden");
    }
    ui.byId("ob-test").disabled = !!s.api_checking;
    ui.byId("ob-test").textContent = s.api_checking ? "Testing…" : "Test connection";
    ui.byId("ob-save").disabled = !!s.api_checking;

    // Step 3
    const c = s.connected || {};
    setTick("tick-brain", "row-brain", c.brain);
    ui.byId("conn-brain-note").textContent = c.brain_note || "Waiting…";
    ui.byId("btn-retry-brain").classList.toggle("hidden", c.brain !== "failed");
    setTick("tick-provider", "row-provider", c.provider);
    ui.byId("conn-provider-note").textContent = c.provider_note || "Waiting…";
    setTick("tick-model", "row-model", c.model_reply);
    ui.byId("conn-model-note").textContent = c.model_note || "Waiting…";
    ui.byId("conn-drive-note").textContent = s.drive_ready
      ? "Drive is ready: Orbit will use your real mouse and keyboard. Esc twice stops it."
      : s.desktop_control
        ? "Drive unlocks after the Esc-twice test on Step 1. You will start in Dry-run."
        : "You will start in Dry-run: Orbit plans and shows where it would act, clicking nothing.";
  }

  ui.onMessage(function (msg) {
    if (msg.type === "onboarding_data") render(msg.data);
  });

  function consent() {
    ui.post("set_share_consent", {
      share: ui.byId("chk-share").checked,
      desktop_control: ui.byId("chk-desktop").checked
    });
  }
  ui.byId("chk-share").addEventListener("change", consent);
  ui.byId("chk-desktop").addEventListener("change", consent);
  ui.byId("btn-open-mic-settings").addEventListener("click", function () {
    ui.post("open_mic_settings", {});
  });
  ui.byId("btn-recheck").addEventListener("click", function () {
    ui.post("recheck_permissions", {});
  });
  ui.byId("ob-toggle-private").addEventListener("click", function () {
    const next = state && state.capture_mode === "app" ? "screen" : "app";
    ui.post("set_privacy", { capture_mode: next, private_app: state ? state.private_app : "" });
  });
  ui.byId("ob-private-app").addEventListener("change", function (e) {
    ui.post("set_privacy", { capture_mode: "app", private_app: e.target.value });
  });

  ui.byId("ob-provider").addEventListener("change", function (e) {
    ui.post("update_settings", { provider: e.target.value, reset_default_model: true });
  });
  ui.byId("ob-test").addEventListener("click", function () {
    ui.post("test_connection", {
      provider: ui.byId("ob-provider").value,
      model: ui.byId("ob-model").value.trim(),
      key: ui.byId("ob-key").value.trim()
    });
  });
  ui.byId("ob-save").addEventListener("click", function () {
    ui.post("save_api_setup", {
      provider: ui.byId("ob-provider").value,
      model: ui.byId("ob-model").value.trim(),
      key: ui.byId("ob-key").value.trim()
    });
    ui.byId("ob-key").value = "";
  });
  ui.byId("btn-retry-brain").addEventListener("click", function () {
    ui.post("retry_connect", {});
  });

  ui.byId("ob-back").addEventListener("click", function () {
    ui.post("onboarding_action", { action: "back" });
  });
  ui.byId("ob-primary").addEventListener("click", function () {
    if (state && state.step === "fr-connected") {
      ui.post("onboarding_action", { action: state.can_primary ? "primary" : "start" });
    } else {
      ui.post("onboarding_action", { action: "primary" });
    }
  });
})();
