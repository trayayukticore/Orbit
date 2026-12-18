(function () {
  "use strict";
  const ui = window.OrbitUI || window.FreefallUI;
  let lastState = null;
  let holdActive = false;

  const MODE_NOTES = {
    "dry-run": "Plans and shows where it would act. Clicks and types nothing.",
    "background": "Acts inside the chosen app without moving your pointer.",
    "drive": "Uses your real mouse and keyboard. Press Esc twice to stop.",
    "guide": "Explains steps and draws pointers on screen without clicking."
  };

  function applyTheme(app) {
    const mode = app === "light" || app === "system" ? app : "dark";
    document.documentElement.setAttribute("data-theme", mode);
  }

  function dotClassForStatus(status, label) {
    if (status === "off") return "dot dot-idle";
    if (status === "connecting") return "dot dot-hold";
    if (status === "unreachable") return "dot dot-error";
    switch (label) {
      case "listening":
      case "thinking":
      case "working":
        return "dot dot-active";
      case "waiting":
      case "paused":
        return "dot dot-hold";
      case "error":
        return "dot dot-error";
      default:
        return "dot dot-ready";
    }
  }

  function badgeClassForApiState(state) {
    switch (state) {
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

  function render(s) {
    lastState = s;
    applyTheme(s.appearance);
    if (s.solid) document.body.classList.add("solid");
    else document.body.classList.remove("solid");

    ui.byId("status-dot").className = dotClassForStatus(s.connection, s.buddy_state);
    ui.byId("status-text").textContent = s.status_label || "Ready";
    ui.byId("provider-pill").textContent = s.provider ? (s.model ? (s.provider + " · " + s.model) : s.provider) : "Demo";

    const splashEl = ui.byId("splash-banner");
    if (splashEl) {
      splashEl.classList.toggle("hidden", !!s.splash_ready || s.connection === "unreachable");
    }

    const apiBadge = ui.byId("api-badge");
    if (apiBadge) {
      const apiState = s.api_state || "READY";
      apiBadge.className = badgeClassForApiState(apiState);
      apiBadge.textContent = apiState.replace(/_/g, " ");
    }

    const brainProb = ui.byId("brain-problem");
    if (s.brain_note && s.connection !== "connected") {
      brainProb.classList.remove("hidden");
      ui.byId("brain-note").textContent = s.brain_note;
      ui.byId("btn-retry").classList.toggle("hidden", s.connection !== "unreachable");
    } else {
      brainProb.classList.add("hidden");
    }

    const sending = ui.byId("sending-row");
    if (s.connection === "connected" && s.sending_text) {
      sending.classList.remove("hidden");
      ui.byId("sending-text").textContent = s.sending_text;
    } else {
      sending.classList.add("hidden");
    }

    const offerEl = ui.byId("model-offer");
    if (s.model_offer) {
      offerEl.classList.remove("hidden");
      ui.byId("offer-note").textContent = s.model_offer.note;
      ui.byId("btn-accept-offer").textContent = s.model_offer.title;
      ui.byId("btn-other-models").classList.toggle("hidden", !s.model_offer.provider);
    } else {
      offerEl.classList.add("hidden");
    }

    ui.byId("talk-keycap").textContent = s.talk_shortcut || "Ctrl+Space";
    const micBtn = ui.byId("btn-talk");
    micBtn.classList.toggle("active", !!s.listening);
    micBtn.setAttribute("aria-label", s.listening ? "Release to stop talking" : "Hold to talk");

    const scNotice = ui.byId("shortcut-notice");
    if (s.shortcut_note) {
      scNotice.classList.remove("hidden");
      ui.byId("shortcut-note").textContent = s.shortcut_note;
      ui.byId("btn-shortcut-action").textContent = s.shortcut_dismissable ? "OK" : "Change";
    } else {
      scNotice.classList.add("hidden");
    }

    const updNotice = ui.byId("update-notice");
    if (s.update_note) {
      updNotice.classList.remove("hidden");
      ui.byId("update-note").textContent = s.update_note;
    } else {
      updNotice.classList.add("hidden");
    }

    const sttNotice = ui.byId("stt-notice");
    if (sttNotice) {
      if (s.stt_note) {
        sttNotice.classList.remove("hidden");
        ui.byId("stt-note").textContent = s.stt_note;
      } else {
        sttNotice.classList.add("hidden");
      }
    }

    const liveChk = ui.byId("chk-live");
    liveChk.checked = !!s.live;
    liveChk.disabled = !s.live_enabled;
    ui.byId("live-dot").className = s.live ? "dot dot-active" : "dot dot-idle";
    ui.byId("live-detail").textContent = s.live
      ? (s.live_detail || "Listening and watching")
      : (s.live_enabled ? "Talk while it watches and acts" : "Available in Preview");

    const modeBtns = ui.byId("mode-segments").querySelectorAll("button[data-mode]");
    modeBtns.forEach(function (btn) {
      const m = btn.getAttribute("data-mode");
      btn.setAttribute("aria-checked", m === s.mode ? "true" : "false");
    });
    let modeNote = "";
    if (s.is_demo && s.mode !== "guide") {
      modeNote = "The Demo model always runs as a dry run (or Guide): it plans and clicks nothing.";
    } else if (s.mode === "background" && (s.capture_mode !== "app" || !s.private_app)) {
      modeNote = "Background mode needs a target app in Settings -> Privacy, or switch to Drive mode to control your full screen.";
    } else {
      modeNote = MODE_NOTES[s.mode] || "";
    }
    ui.byId("mode-note").textContent = modeNote;

    const dryBanner = ui.byId("dry-run-banner");
    if (dryBanner) {
      dryBanner.classList.toggle("hidden", !!s.is_demo || s.mode !== "dry-run");
    }

    const confirmSec = ui.byId("confirm-section");
    if (s.pending_confirm) {
      confirmSec.classList.remove("hidden");
      ui.byId("confirm-summary").textContent = s.pending_confirm.summary;
      ui.byId("confirm-countdown").textContent = s.pending_confirm.remaining_s + " s";
    } else {
      confirmSec.classList.add("hidden");
    }

    const ansSec = ui.byId("answer-section");
    if (s.answer) {
      ansSec.classList.remove("hidden");
      ui.byId("answer-text").textContent = s.answer;
      ui.byId("answer-note").textContent = s.answer_note || "";
    } else {
      ansSec.classList.add("hidden");
    }

    const nowSec = ui.byId("now-section");
    if (s.current_task) {
      nowSec.classList.remove("hidden");
      ui.byId("now-title").textContent = s.current_task.title;
      ui.byId("now-elapsed").textContent = s.current_task.elapsed_text || "0:00";
      const stepsEl = ui.byId("now-steps");
      stepsEl.innerHTML = "";
      (s.current_task.steps || []).forEach(function (st) {
        const glyph = st.status === "done" ? "✓" : st.status === "failed" ? "✕" : st.status === "waiting" ? "◷" : "•";
        const row = ui.el("div", { class: "step-row" }, [
          ui.el("span", { class: "caption", text: glyph }),
          ui.el("span", { class: "trunc flex-1 small-text", text: st.text }),
          ui.el("span", { class: "mono muted", text: st.duration_text || "" })
        ]);
        stepsEl.appendChild(row);
      });
    } else {
      nowSec.classList.add("hidden");
    }

    const recEl = ui.byId("recent-list");
    recEl.innerHTML = "";
    const rec = s.recent || [];
    if (rec.length === 0) {
      recEl.appendChild(ui.el("div", { class: "muted small-text", text: "Nothing yet. Ask for something above." }));
    } else {
      rec.forEach(function (t) {
        const row = ui.el("div", { class: "task-row" }, [
          ui.el("span", { class: "caption", text: t.landed ? "✓" : "✕" }),
          ui.el("span", { class: "trunc flex-1", text: t.title }),
          ui.el("span", { class: "mono muted", text: t.duration_text || "" }),
          ui.el("span", { class: "caption w-34-right", text: t.ago || "" })
        ]);
        recEl.appendChild(row);
      });
    }
  }

  ui.onMessage(function (msg) {
    if (msg.type === "state") render(msg.data);
  });

  ui.byId("ask-form").addEventListener("submit", function (ev) {
    ev.preventDefault();
    const input = ui.byId("ask-input");
    const text = input.value.trim();
    if (!text) return;
    ui.post("ask", { text: text, replay: false });
    input.value = "";
  });

  const talkBtn = ui.byId("btn-talk");
  talkBtn.addEventListener("pointerdown", function (ev) {
    if (ev.button !== 0) return;
    ev.preventDefault();
    holdActive = true;
    try { talkBtn.setPointerCapture(ev.pointerId); } catch (_) {}
    ui.post("talk_down", {});
  });
  function releaseTalk() {
    if (!holdActive) return;
    holdActive = false;
    ui.post("talk_up", {});
  }
  talkBtn.addEventListener("pointerup", releaseTalk);
  talkBtn.addEventListener("pointercancel", releaseTalk);
  talkBtn.addEventListener("lostpointercapture", releaseTalk);
  talkBtn.addEventListener("click", function (ev) {
    if (ev.detail === 0) {
      ui.post("toggle_talk", {});
    }
  });

  ui.byId("btn-retry").addEventListener("click", function () { ui.post("retry_connect", {}); });
  ui.byId("btn-accept-offer").addEventListener("click", function () { ui.post("accept_model_offer", {}); });
  ui.byId("btn-other-models").addEventListener("click", function () { ui.post("open_window", { window: "settings", pane: "models" }); });
  ui.byId("btn-shortcut-action").addEventListener("click", function () {
    if (lastState && lastState.shortcut_dismissable) ui.post("dismiss_shortcut_note", {});
    else ui.post("open_window", { window: "settings", pane: "shortcuts" });
  });
  ui.byId("btn-update-download").addEventListener("click", function () { ui.post("open_update", {}); });
  ui.byId("btn-update-later").addEventListener("click", function () { ui.post("dismiss_update", {}); });
  ui.byId("chk-live").addEventListener("change", function (e) { ui.post("set_live", { enabled: !!e.target.checked }); });

  ui.byId("mode-segments").addEventListener("click", function (ev) {
    const btn = ev.target.closest("button[data-mode]");
    if (btn) ui.post("set_mode", { mode: btn.getAttribute("data-mode") });
  });
  const switchDriveBtn = ui.byId("btn-switch-drive");
  if (switchDriveBtn) {
    switchDriveBtn.addEventListener("click", function () {
      ui.post("set_mode", { mode: "drive" });
    });
  }

  ui.byId("btn-confirm-cancel").addEventListener("click", function () {
    if (lastState && lastState.pending_confirm) {
      ui.post("confirm_reply", { id: lastState.pending_confirm.id, approved: false });
    }
  });
  ui.byId("btn-confirm-now").addEventListener("click", function () {
    if (lastState && lastState.pending_confirm) {
      ui.post("confirm_reply", { id: lastState.pending_confirm.id, approved: true });
    }
  });

  ui.byId("btn-answer-dismiss").addEventListener("click", function () { ui.post("dismiss_answer", {}); });
  ui.byId("btn-answer-copy").addEventListener("click", function () { ui.post("copy_answer", {}); });
  ui.byId("btn-answer-insert").addEventListener("click", function () { ui.post("insert_answer", {}); });
  ui.byId("btn-stop").addEventListener("click", function () { ui.post("stop_task", {}); });

  ui.byId("btn-see-all").addEventListener("click", function () { ui.post("open_window", { window: "history" }); });
  ui.byId("btn-history").addEventListener("click", function () { ui.post("open_window", { window: "history" }); });
  ui.byId("btn-settings").addEventListener("click", function () { ui.post("open_window", { window: "settings" }); });
  ui.byId("btn-settings-top").addEventListener("click", function () { ui.post("open_window", { window: "settings" }); });
  ui.byId("btn-quit").addEventListener("click", function () { ui.post("quit", {}); });
})();
