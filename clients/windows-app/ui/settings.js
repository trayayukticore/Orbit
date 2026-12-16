(function () {
  "use strict";
  const ui = window.FreefallUI;
  let state = null;
  let activePane = "general";

  const PANES = ["general", "voice", "models", "safety", "shortcuts", "privacy", "about"];
  const PANE_TITLES = {
    general: "General",
    voice: "Voice",
    models: "Models",
    safety: "Safety",
    shortcuts: "Shortcuts",
    privacy: "Privacy",
    about: "About"
  };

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

  function render(s) {
    state = s;
    if (s.requested_pane) showPane(s.requested_pane);
    const st = s.settings;
    setRadio("set-mode-seg", "data-mode", st.mode);
    const driveBtn = ui.byId("set-mode-seg").querySelector("button[data-mode='drive']");
    if (driveBtn) driveBtn.disabled = !st.drive_consent;

    ui.byId("rng-speed").value = String(st.speed);
    ui.byId("chk-show-buddy").checked = !!st.show_buddy;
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
    const activeProv = (s.providers || []).find(function (p) { return p.name === st.provider; });
    ui.byId("provider-hint").textContent = activeProv ? activeProv.key_hint : "";

    const keysEl = ui.byId("keys-list");
    keysEl.innerHTML = "";
    (s.key_statuses || []).forEach(function (k) {
      const inp = ui.el("input", {
        type: "password",
        placeholder: k.masked ? ("Saved (" + k.masked + ")") : "Paste API key",
        class: "field-input mono",
        style: "width:210px;",
        "aria-label": k.provider + " API key"
      });
      const saveBtn = ui.el("button", { type: "button", class: "btn", text: "Save" });
      saveBtn.addEventListener("click", function () {
        if (!inp.value.trim()) return;
        ui.post("save_key", { provider: k.provider, account: k.account, key: inp.value.trim() });
        inp.value = "";
      });
      const delBtn = ui.el("button", { type: "button", class: "btn-link", text: "Remove" });
      delBtn.classList.toggle("hidden", !k.saved);
      delBtn.addEventListener("click", function () {
        ui.post("remove_key", { account: k.account });
      });
      keysEl.appendChild(ui.el("div", { class: "setting-row", style: "align-items:center;" }, [
        ui.el("span", { class: "setting-label", text: k.provider }),
        inp,
        saveBtn,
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

    ui.byId("about-version").textContent = "Version " + (s.version || "0.2.0");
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
  ui.byId("btn-check-updates").addEventListener("click", function () { ui.post("check_updates", {}); });
})();
