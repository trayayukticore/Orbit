(function () {
  "use strict";
  const ui = window.FreefallUI;
  let allTasks = [];
  let selectedId = null;
  let query = "";

  function visibleTasks() {
    if (!query) return allTasks;
    const q = query.toLowerCase();
    return allTasks.filter(function (t) { return (t.title || "").toLowerCase().includes(q); });
  }

  function render() {
    const tasks = visibleTasks();
    const listEl = ui.byId("task-list");
    listEl.innerHTML = "";
    tasks.forEach(function (t) {
      const btn = ui.el("button", {
        type: "button",
        class: "hist-item",
        "aria-selected": t.id === selectedId ? "true" : "false"
      }, [
        ui.el("span", { class: "caption", text: t.state === "done" ? "✓" : t.state === "active" ? "•" : "✕" }),
        ui.el("span", { text: t.title, style: "flex:1;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;" }),
        ui.el("span", { class: "mono muted", text: t.duration_text || "" })
      ]);
      btn.addEventListener("click", function () { selectedId = t.id; render(); });
      listEl.appendChild(btn);
    });

    const chosen = tasks.find(function (t) { return t.id === selectedId; }) || tasks[0] || null;
    if (chosen) selectedId = chosen.id;

    ui.byId("empty-detail").classList.toggle("hidden", !!chosen);
    ui.byId("task-detail").classList.toggle("hidden", !chosen);
    if (!chosen) return;

    ui.byId("detail-title").textContent = chosen.title;
    ui.byId("detail-meta").textContent = chosen.meta || "";
    const notesEl = ui.byId("detail-notes");
    if (chosen.notes && chosen.notes.length) {
      notesEl.textContent = chosen.notes.join(" ");
      notesEl.classList.remove("hidden");
    } else {
      notesEl.classList.add("hidden");
    }

    const stepsEl = ui.byId("detail-steps");
    stepsEl.innerHTML = "";
    const steps = chosen.steps || [];
    const maxTotal = Math.max(1, ...steps.map(function (s) { return s.total_ms || 0; }));
    steps.forEach(function (s, idx) {
      const bar = ui.el("div", { class: "clock-bar" });
      [
        [s.see, "var(--ink-3)"],
        [s.send, "var(--ink-3)"],
        [s.think, "var(--canopy)"],
        [s.act, "var(--canopy-hi)"],
        [s.app, "var(--sky)"],
        [s.check, "var(--sky)"]
      ].forEach(function (seg) {
        if (seg[0] && seg[0] > 0) {
          const piece = document.createElement("span");
          piece.style.width = ((seg[0] / maxTotal) * 100).toFixed(1) + "%";
          piece.style.background = seg[1];
          bar.appendChild(piece);
        }
      });
      const row = ui.el("div", { style: "padding:10px 12px;" + (idx > 0 ? "border-top:1px solid var(--hairline);" : "") }, [
        ui.el("div", { class: "row", style: "margin-bottom:4px;" }, [
          ui.el("span", { class: "mono muted", text: String(idx + 1) }),
          ui.el("span", { text: s.text || s.line, style: "flex:1;" }),
          ui.el("span", { class: "mono muted", text: s.duration_text || "" })
        ]),
        bar
      ]);
      stepsEl.appendChild(row);
    });
  }

  ui.onMessage(function (msg) {
    if (msg.type === "history_data") {
      allTasks = msg.data.tasks || [];
      render();
    }
  });

  ui.byId("search-box").addEventListener("input", function (e) {
    query = e.target.value;
    render();
  });

  ui.byId("btn-replay").addEventListener("click", function () {
    const t = visibleTasks().find(function (x) { return x.id === selectedId; });
    if (t) ui.post("replay_task", { title: t.title });
  });

  ui.byId("btn-copy-log").addEventListener("click", function () {
    const t = visibleTasks().find(function (x) { return x.id === selectedId; });
    if (t) {
      ui.post("copy_history", { id: t.id });
      ui.byId("hist-feedback").textContent = "Copied";
    }
  });

  ui.byId("btn-delete-task").addEventListener("click", function () {
    if (selectedId) {
      ui.post("delete_history", { id: selectedId });
      selectedId = null;
    }
  });
})();
