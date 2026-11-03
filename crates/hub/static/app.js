// Lockdown hub page: small progressive enhancements. Everything works without it.
(() => {
  // Live pages reload when alarms change, unless someone is typing.
  if (document.body.hasAttribute("data-live") && window.EventSource) {
    let timer;
    const es = new EventSource("/live");
    es.addEventListener("change", () => {
      clearTimeout(timer);
      timer = setTimeout(() => {
        const a = document.activeElement;
        if (!a || !["INPUT", "TEXTAREA", "SELECT"].includes(a.tagName)) location.reload();
      }, 400);
    });
  }

  // Confirmation sheets: Esc cancels (Enter confirms, on the focused button).
  const sheet = document.querySelector("form[data-sheet]");
  if (sheet) {
    document.addEventListener("keydown", (e) => {
      if (e.key === "Escape") {
        const c = sheet.querySelector("[data-cancel]");
        if (c) location.href = c.href;
      }
    });
  }

  // The More menu closes when you click elsewhere.
  document.addEventListener("click", (e) => {
    document.querySelectorAll("details.more[open]").forEach((d) => { if (!d.contains(e.target)) d.open = false; });
  });

  // The alarm's note: double-click (or Enter on it) to edit; Ctrl+Enter
  // saves, Esc cancels. Without JavaScript the form just shows.
  const note = document.querySelector("form[data-note]");
  if (note) {
    const view = note.querySelector(".note-view");
    const text = note.querySelector("textarea");
    const original = text.value;
    note.classList.add("js");
    const edit = () => { note.classList.add("editing"); text.focus(); text.setSelectionRange(text.value.length, text.value.length); };
    const cancel = () => { text.value = original; note.classList.remove("editing"); };
    view.addEventListener("dblclick", edit);
    view.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); edit(); } });
    note.querySelector("[data-note-cancel]").addEventListener("click", cancel);
    text.addEventListener("keydown", (e) => {
      if (e.key === "Escape") cancel();
      else if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); note.requestSubmit(); }
    });
  }

  // "Are you sure?" for destructive buttons.
  document.querySelectorAll("form[data-confirm]").forEach((f) =>
    f.addEventListener("submit", (e) => {
      if (!confirm(f.dataset.confirm)) e.preventDefault();
    })
  );

  // Person page: show what the chosen entity says right now.
  const keys = new Set([...document.querySelectorAll("[data-entity]")].map((i) => i.dataset.entity));
  keys.forEach((key) => {
    const ent = document.querySelector(`[data-entity="${key}"]`);
    const st = document.querySelector(`[data-states="${key}"]`);
    const out = document.querySelector(`[data-now="${key}"]`);
    const update = async () => {
      const e = ent.value.trim();
      if (!e) { out.textContent = "No entity chosen."; return; }
      try {
        const r = await fetch(`/entity-state?entity=${encodeURIComponent(e)}&states=${encodeURIComponent(st.value)}`);
        const j = await r.json();
        if (!j.found) { out.textContent = "Home Assistant has no entity with that ID."; return; }
        out.innerHTML = "";
        out.append("Right now: ");
        const code = document.createElement("code"); code.textContent = j.state; out.append(code, " → ");
        const span = document.createElement("span"); span.className = `presence ${j.result.toLowerCase()}`; span.textContent = j.result;
        out.append(span);
      } catch (_) { /* offline; leave it */ }
    };
    ent.addEventListener("change", update);
    st.addEventListener("change", update);
  });
})();
