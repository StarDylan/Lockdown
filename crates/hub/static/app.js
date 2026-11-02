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

  // Confirmation sheets: Enter confirms, Esc cancels (Shift+Enter is a new line).
  const sheet = document.querySelector("form[data-sheet]");
  if (sheet) {
    document.addEventListener("keydown", (e) => {
      if (e.key === "Escape") {
        const c = sheet.querySelector("[data-cancel]");
        if (c) location.href = c.href;
      } else if (e.key === "Enter" && !e.shiftKey && e.target.tagName === "TEXTAREA") {
        e.preventDefault();
        sheet.requestSubmit();
      }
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
