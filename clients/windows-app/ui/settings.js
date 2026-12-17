(function () {
  "use strict";
  const ui = window.OrbitUI || window.FreefallUI;
  let state = null;
  let activePane = "general";

  const PANES = ["general", "voice", "models", "safety", "shortcuts", "privacy", "diagnostics", "about"];
  const PANE_TITLES = {
    general: "General",
    voice: "Voice",
    models: "AI & Models",
    safety: "Safety",
    shortcuts: "Shortcuts",
    privacy: "Privacy",
    diagnostics: "Diagnostics",
    about: "About"
  };

  function applyTheme(app) {
    const mode = app === "light" || app === "system" ? app : "dark";
    document.documentElement.setAttribute("data-theme", mode);
  }

  function showPane(name) {
    if (!PANES.includes(name)) name = "general";
    activePane = name;
    ui.byId("pane-title").textContent = PANE_TITLES[name];
    PANES.forEach(function (p) {
      ui.byId("pane-" + p).classList.toggle("hidden", p !== name);
      const btn = document.querySelector("nav.sidebar button[data-pane='" + p + "']");
      if (btn) btn.setAttribute("aria-selected", p === name ? "true" : "false");
    });
  }

  function setRadio(containerId, attr, value) {
    const el = ui.byId(containerId);
    if (!el) return;
    el.querySelectorAll("button").forEach(function (b) {
      b.setAttribute("aria-checked", b.getAttribute(attr) === value ? "true" : "false");
    });
  }

  function badgeClassForState(apiState) {
    switch (apiState) {
      case "READY":
      case "AUTHENTICATED":
      case "MODEL_AVAILABLE":
        return "badge badge-ready";
      case "CHECKING":
        return "badge badge-info";
      case "INVALID_KEY":
      case "ACCESS_DENIED":
      case "MODEL_UNAVAILABLE":
      case "QUOTA_EXCEEDED":
        return "badge badge-error";
      default:
        return "badge badge-warn";
    }
  }

  function renderCaps(caps) {
    const wrap = ui.byId("provider-caps");
    if (!wrap) return;
    wrap.innerHTML = "";
    if (!caps) return;
    const entries = [
      ["Text", caps.text_generation],
      ["Vision", caps.image_understanding],
      ["Streaming", caps.streaming],
      ["Structured", caps.structured_output],
      ["Tools", caps.tool_calling],
      ["Local", caps.local_execution]
    ];
    entries.forEach(function (pair) {
      wrap.appendChild(ui.el("span", {
        class: pair[1] ? "cap-pill cap-on" : "cap-pill cap-off",
        text: pair[0] + (pair[1] ? " ✓" : "")
      }));
    });
  }

  function renderDiagnostics(s) {
    const grid = ui.byId("diag-grid");
    if (!grid || !s.diagnostics) return;
    const d = s.diagnostics;
    grid.innerHTML = "";
    const rows = [
      ["Orbit Version", d.version || "0.3.0"],
      ["Backend Status", d.backend_status || "Unknown"],
      ["WebView2 Runtime", d.webview2_version || "Not detected"],
      ["Microphones", String(d.mic_count || 0) + " detected"],
      ["Offline Voices", String(d.voices_count || 0)],
      ["Global Hooks", d.hooks_active ? "Installed" : "Inactive"],
      ["Active Provider", (d.active_provider || "") + " (" + (d.active_model || "") + ")"],
      ["API State", (d.api_diag && d.api_diag.state) ? d.api_diag.state : "UNKNOWN"],
      ["Local Endpoint", d.local_endpoint || ""],
      ["Discovered Local Models", String(d.discovered_models_count || 0)],
      ["Local Capture Check", d.capture_check_note || "Not tested yet"],
      ["Last Error", d.last_error || "None"]
    ];
    rows.forEach(function (pair) {
      grid.appendChild(ui.el("span", { class: "muted", text: pair[0] }));
      grid.appendChild(ui.el("span", { class: "mono selectable", text: pair[1] }));
    });
  }

  function render(s) {
    state = s;
    const st = s.settings;
    applyTheme(st.appearance);
    if (s.requested_pane) showPane(s.requested_pane);

    setRadio("appearance-seg", "data-appearance", st.appearance || "dark");
    setRadio("set-mode-seg", "data-mode", st.mode);
    const driveBtn = ui.byId("set-mode-seg").querySelector("button[data-mode='drive']");
    if (driveBtn) driveBtn.disabled = !st.drive_consent;

    ui.byId("rng-speed").value = String(st.speed);
    ui.byId("chk-show-buddy").checked = !!st.show_buddy;
    ui.byId("chk-robot-companion").checked = !!st.robot_companion;
    ui.byId("chk-follow-cursor").checked = !!st.follow_cursor;
    ui.byId("chk-drawing-on").checked = !!st.drawing_on;
    ui.byId("chk-drawings-visible").checked = !!st.drawings_visible;
    setRadio("cursor-speed-seg", "data-speed", st.cursor_speed);

    ui.byId("chk-autostart").checked = !!st.open_at_login;
    ui.byId("chk-update-daily").checked = !!st.update_daily_check;

    ui.byId("chk-confirm-risky").checked = !!st.confirm_risky;
    ui.byId("txt-countdown").textContent = st.countdown + " s";
    ui.byId("chk-drive-consent").checked = !!st.drive_consent;
    setRadio("tol-seg", "data-tol", st.pointer_tolerance);

    const provSel = ui.byId("sel-provider");
    provSel.innerHTML = "";
    (s.providers || []).forEach(function (p) {
      if (p.hidden) return;
      provSel.appendChild(ui.el("option", { value: p.name, text: p.name }));
    });
    provSel.value = st.provider;
    ui.byId("inp-model").value = st.model;

    const dl = ui.byId("discovered-models");
    if (dl) {
      dl.innerHTML = "";
      (s.discovered_models || []).forEach(function (m) {
        dl.appendChild(ui.el("option", { value: m }));
      });
    }
    const localCount = ui.byId("local-models-count");
    if (localCount) {
      localCount.textContent = (s.discovered_models && s.discovered_models.length)
        ? (s.discovered_models.length + " models ready in model dropdown")
        : "";
    }

    const activeProv = (s.providers || []).find(function (p) { return p.name === st.provider; });
    ui.byId("provider-hint").textContent = activeProv ? activeProv.key_hint : "";
    renderCaps(activeProv ? activeProv.caps : null);

    const diag = s.api_diag;
    const badge = ui.byId("api-state-badge");
    if (diag && badge) {
      badge.className = badgeClassForState(diag.state);
      badge.textContent = String(diag.state || "READY").replace(/_/g, " ");
      ui.byId("last-validated-note").textContent = s.last_validated || "";
      const box = ui.byId("api-diag-box");
      if (diag.detail) {
        box.classList.remove("hidden");
        box.classList.toggle("card-danger", diag.state === "INVALID_KEY" || diag.state === "ACCESS_DENIED" || diag.state === "MODEL_UNAVAILABLE" || diag.state === "QUOTA_EXCEEDED");
        box.classList.toggle("card-ok", diag.state === "READY");
        ui.byId("api-diag-title").textContent = diag.title || "";
        ui.byId("api-diag-detail").textContent = diag.detail || "";
        ui.byId("api-diag-rec").textContent = diag.recommendation || "";
      } else {
        box.classList.add("hidden");
      }
    }

    ui.byId("inp-local-endpoint").value = st.local_endpoint || "http://127.0.0.1:11434/v1";

    const keysEl = ui.byId("keys-list");
    keysEl.innerHTML = "";
    (s.key_statuses || []).forEach(function (k) {
      const inp = ui.el("input", {
        type: "password",
        placeholder: k.masked ? ("Saved (" + k.masked + ")") : "Paste API key",
        class: "field-input mono w-200",
        "aria-label": k.provider + " API key"
      });
      const eyeBtn = ui.el("button", { type: "button", class: "btn btn-compact", text: "Show" });
      eyeBtn.addEventListener("click", function () {
        const showing = inp.type === "text";
        inp.type = showing ? "password" : "text";
        eyeBtn.textContent = showing ? "Show" : "Hide";
      });
      const testBtn = ui.el("button", { type: "button", class: "btn btn-compact", text: "Test" });
      testBtn.addEventListener("click", function () {
        const val = inp.value.trim();
        ui.post("test_connection", {
          provider: k.provider,
          model: st.provider === k.provider ? st.model : null,
          key: val || null,
          local_endpoint: st.local_endpoint
        });
      });
      const saveBtn = ui.el("button", { type: "button", class: "btn btn-compact", text: "Save" });
      saveBtn.addEventListener("click", function () {
        if (!inp.value.trim()) return;
        ui.post("save_key", { provider: k.provider, account: k.account, key: inp.value.trim(), force: false });
        inp.value = "";
      });
      const forceBtn = ui.el("button", { type: "button", class: "btn-link", text: "Force Save" });
      const canForce = diag && (diag.state === "OFFLINE" || diag.state === "NETWORK_ERROR" || diag.state === "TIMEOUT");
      forceBtn.classList.toggle("hidden", !canForce);
      forceBtn.addEventListener("click", function () {
        if (!inp.value.trim()) return;
        ui.post("save_key", { provider: k.provider, account: k.account, key: inp.value.trim(), force: true });
        inp.value = "";
      });
      const delBtn = ui.el("button", { type: "button", class: "btn-link", text: "Remove" });
      delBtn.classList.toggle("hidden", !k.saved);
      delBtn.addEventListener("click", function () {
        ui.post("remove_key", { account: k.account });
      });
      keysEl.appendChild(ui.el("div", { class: "setting-row align-center" }, [
        ui.el("span", { class: "setting-label", text: k.provider }),
        inp,
        eyeBtn,
        testBtn,
        saveBtn,
        forceBtn,
        delBtn
      ]));
    });

    ui.byId("chk-auto-brain").checked = !!st.auto_start_brain;
    ui.byId("inp-brain-url").value = st.brain_url;

    setRadio("cap-seg", "data-cap", st.capture_mode);
    ui.byId("set-private-row").classList.toggle("hidden", st.capture_mode !== "app");
    const appSel = ui.byId("sel-set-private-app");
    appSel.innerHTML = "<option value=''>Pick an app</option>";
    (s.running_apps || []).forEach(function (name) {
      appSel.appendChild(ui.el("option", { value: name, text: name }));
    });
    appSel.value = st.private_app || "";
    ui.byId("chk-see-freefall").checked = !!st.let_model_see_freefall;
    ui.byId("chk-memory").checked = !!st.memory_enabled;

    ui.byId("sc-talk").textContent = s.talk_shortcut || "Ctrl+Space";
    ui.byId("sc-open").textContent = s.open_shortcut || "Ctrl+Shift+Space";
    ui.byId("sc-warning").textContent = s.shortcut_note || "";

    const micSel = ui.byId("sel-mic");
    micSel.innerHTML = "<option value=''>Default microphone</option>";
    (s.microphones || []).forEach(function (m) {
      micSel.appendChild(ui.el("option", { value: m.id, text: m.name }));
    });
    micSel.value = st.mic_device_id || "";

    const langSel = ui.byId("sel-lang");
    langSel.innerHTML = "";
    (s.languages || []).forEach(function (l) {
      langSel.appendChild(ui.el("option", { value: l.code, text: l.name }));
    });
    langSel.value = st.voice_language || "";
    ui.byId("chk-voice-local").checked = !!st.voice_local;
    ui.byId("chk-voice-on").checked = !!st.voice_on;
    ui.byId("sel-voice-engine").value = st.voice_engine || "system";

    renderDiagnostics(s);
    ui.byId("about-version").textContent = "Version " + (s.version || "0.3.0");
  }

  document.querySelector("nav.sidebar").addEventListener("click", function (ev) {
    const btn = ev.target.closest("button[data-pane]");
    if (btn) showPane(btn.getAttribute("data-pane"));
  });

  ui.onMessage(function (msg) {
    if (msg.type === "settings_data") render(msg.data);
  });

  function patch(partial) {
    ui.post("update_settings", partial);
  }

  ui.byId("appearance-seg").addEventListener("click", function (ev) {
    const btn = ev.target.closest("button[data-appearance]");
    if (btn) patch({ appearance: btn.getAttribute("data-appearance") });
  });
  ui.byId("chk-robot-companion").addEventListener("change", function (e) { patch({ robot_companion: e.target.checked }); });
  ui.byId("set-mode-seg").addEventListener("click", function (ev) {
    const btn = ev.target.closest("button[data-mode]");
    if (btn && !btn.disabled) ui.post("set_mode", { mode: btn.getAttribute("data-mode") });
  });
  ui.byId("rng-speed").addEventListener("change", function (e) { patch({ speed: parseFloat(e.target.value) }); });
  ui.byId("chk-show-buddy").addEventListener("change", function (e) { patch({ show_buddy: e.target.checked }); });
  ui.byId("chk-follow-cursor").addEventListener("change", function (e) { patch({ follow_cursor: e.target.checked }); });
  ui.byId("chk-drawing-on").addEventListener("change", function (e) { patch({ drawing_on: e.target.checked }); });
  ui.byId("chk-drawings-visible").addEventListener("change", function (e) { patch({ drawings_visible: e.target.checked }); });
  ui.byId("cursor-speed-seg").addEventListener("click", function (ev) {
    const btn = ev.target.closest("button[data-speed]");
    if (btn) patch({ cursor_speed: btn.getAttribute("data-speed") });
  });
  ui.byId("chk-autostart").addEventListener("change", function (e) { patch({ open_at_login: e.target.checked }); });
  ui.byId("chk-update-daily").addEventListener("change", function (e) { patch({ update_daily_check: e.target.checked }); });
  ui.byId("btn-run-onboarding").addEventListener("click", function () { ui.post("open_window", { window: "onboarding" }); });

  ui.byId("chk-confirm-risky").addEventListener("change", function (e) { patch({ confirm_risky: e.target.checked }); });
  ui.byId("btn-cd-dec").addEventListener("click", function () {
    if (state) patch({ countdown: Math.max(1, state.settings.countdown - 1) });
  });
  ui.byId("btn-cd-inc").addEventListener("click", function () {
    if (state) patch({ countdown: Math.min(10, state.settings.countdown + 1) });
  });
  ui.byId("chk-drive-consent").addEventListener("change", function (e) { patch({ drive_consent: e.target.checked }); });
  ui.byId("tol-seg").addEventListener("click", function (ev) {
    const btn = ev.target.closest("button[data-tol]");
    if (btn) patch({ pointer_tolerance: btn.getAttribute("data-tol") });
  });

  ui.byId("sel-provider").addEventListener("change", function (e) { patch({ provider: e.target.value, reset_default_model: true }); });
  ui.byId("inp-model").addEventListener("change", function (e) { patch({ model: e.target.value }); });
  ui.byId("inp-local-endpoint").addEventListener("change", function (e) { patch({ local_endpoint: e.target.value }); });
  ui.byId("btn-test-conn").addEventListener("click", function () {
    if (!state) return;
    ui.post("test_connection", {
      provider: ui.byId("sel-provider").value,
      model: ui.byId("inp-model").value,
      local_endpoint: ui.byId("inp-local-endpoint").value
    });
  });
  ui.byId("btn-probe-local").addEventListener("click", function () {
    const ep = ui.byId("inp-local-endpoint").value.trim() || "http://127.0.0.1:11434/v1";
    const prov = ui.byId("sel-provider").value;
    const backend = prov === "LM Studio" ? "lmstudio" : (prov === "Local OpenAI-Compatible" ? "openai-compatible" : "ollama");
    ui.post("probe_local_models", { endpoint: ep, backend: backend });
  });
  ui.byId("chk-auto-brain").addEventListener("change", function (e) { patch({ auto_start_brain: e.target.checked }); });
  ui.byId("inp-brain-url").addEventListener("change", function (e) { patch({ brain_url: e.target.value }); });

  ui.byId("cap-seg").addEventListener("click", function (ev) {
    const btn = ev.target.closest("button[data-cap]");
    if (btn) patch({ capture_mode: btn.getAttribute("data-cap") });
  });
  ui.byId("sel-set-private-app").addEventListener("change", function (e) { patch({ private_app: e.target.value }); });
  ui.byId("chk-see-freefall").addEventListener("change", function (e) { patch({ let_model_see_freefall: e.target.checked }); });
  ui.byId("chk-memory").addEventListener("change", function (e) { patch({ memory_enabled: e.target.checked }); });
  ui.byId("btn-clear-memory").addEventListener("click", function () { ui.post("clear_memory", {}); });

  ui.byId("sel-mic").addEventListener("change", function (e) { patch({ mic_device_id: e.target.value || null }); });
  ui.byId("sel-lang").addEventListener("change", function (e) { patch({ voice_language: e.target.value }); });
  ui.byId("chk-voice-local").addEventListener("change", function (e) { patch({ voice_local: e.target.checked }); });
  ui.byId("chk-voice-on").addEventListener("change", function (e) { patch({ voice_on: e.target.checked }); });
  ui.byId("sel-voice-engine").addEventListener("change", function (e) { patch({ voice_engine: e.target.value }); });

  ui.byId("btn-diag-refresh").addEventListener("click", function () { ui.post("refresh_diagnostics", {}); });
  ui.byId("btn-diag-capture").addEventListener("click", function () { ui.post("test_capture", {}); });
  ui.byId("btn-diag-copy").addEventListener("click", function () {
    if (!state || !state.diagnostics) return;
    const text = JSON.stringify(state.diagnostics, null, 2);
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).then(function () {
        ui.byId("diag-copy-note").textContent = "Copied";
      });
    }
  });
  ui.byId("btn-check-updates").addEventListener("click", function () { ui.post("check_updates", {}); });
})();
