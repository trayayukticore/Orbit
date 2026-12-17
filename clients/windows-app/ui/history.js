(function () {
  "use strict";
  const ui = window.OrbitUI || window.FreefallUI;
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
        ui.el("span", { class: "flex-1 trunc", text: t.title }),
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
      const total = Math.max(0, Number(s.total_ms || 0));
      const prog = ui.el("progress", {
        class: "clock-progress",
        max: String(maxTotal),
        value: String(total)
      });
      const row = ui.el("div", { class: idx > 0 ? "hist-step-item-sep" : "hist-step-item" }, [
        ui.el("div", { class: "row mb-4" }, [
          ui.el("span", { class: "mono muted", text: String(idx + 1) }),
          ui.el("span", { class: "flex-1", text: s.text || s.line }),
          ui.el("span", { class: "mono muted", text: s.duration_text || "" })
        ]),
        prog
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

  const clearBtn = ui.byId("btn-clear-history");
  if (clearBtn) {
    clearBtn.addEventListener("click", function () {
      selectedId = null;
      ui.post("clear_history", {});
    });
  }
})();
