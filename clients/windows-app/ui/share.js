(function () {
  "use strict";
  const ui = window.FreefallUI;
  let state = null;

  function render(s) {
    state = s;
    ui.byId("disclosure-body").textContent = s.disclosure_text || "";
    const newEl = ui.byId("disclosure-new");
    if (s.disclosure_new_line) {
      newEl.textContent = s.disclosure_new_line;
      newEl.classList.remove("hidden");
    } else {
      newEl.classList.add("hidden");
    }

    const isApp = s.capture_mode === "app";
    ui.byId("private-picker").classList.toggle("hidden", !isApp);
    ui.byId("share-hint").textContent = isApp ? (s.sending_text || "") : (s.private_hint || "");
    ui.byId("btn-toggle-private").textContent = isApp ? "Share the whole screen" : "Use Private mode instead";

    const sel = ui.byId("sel-private-app");
    const apps = s.running_apps || [];
    sel.innerHTML = "<option value=''>Pick an app</option>";
    apps.forEach(function (name) {
      sel.appendChild(ui.el("option", { value: name, text: name }));
    });
    sel.value = s.private_app || "";
    ui.byId("btn-accept").disabled = isApp && !s.private_app;
  }

  ui.onMessage(function (msg) {
    if (msg.type === "state") render(msg.data);
  });

  ui.byId("sel-private-app").addEventListener("change", function (e) {
    ui.post("set_privacy", { capture_mode: "app", private_app: e.target.value });
  });

  ui.byId("btn-toggle-private").addEventListener("click", function () {
    const next = state && state.capture_mode === "app" ? "screen" : "app";
    ui.post("set_privacy", { capture_mode: next, private_app: state ? state.private_app : "" });
  });

  ui.byId("btn-accept").addEventListener("click", function () {
    ui.post("accept_disclosure", {});
  });
})();
