// Lockdown hub: small enhancements on top of htmx. Every page works without them.
(() => {
  // Live updates (ui.md): when an incident changes, re-fetch the parts of
  // the page marked data-refresh, unless someone is typing or has ticked rows.
  let es, timer;
  const busy = () => {
    const a = document.activeElement;
    return (a && ["INPUT", "TEXTAREA", "SELECT"].includes(a.tagName) && a.type !== "checkbox")
      || document.querySelector("[data-refresh] input[name=n]:checked")
      || document.querySelector("details.more[open]");
  };
  const refresh = () => {
    if (busy()) { timer = setTimeout(refresh, 2000); return; }
    document.querySelectorAll("[data-refresh]").forEach((el) =>
      htmx.ajax("GET", el.dataset.refresh, { target: el, swap: "outerHTML" }));
  };
  // The "Live" badge only reports whether updates are arriving.
  let live = false;
  const showLive = () => document.querySelectorAll("[data-live-status]").forEach((el) => {
    el.classList.toggle("off", !live);
    el.title = live ? "This page updates by itself" : "Reconnecting: reload to see the latest";
    el.querySelector("span").textContent = live ? "Live" : "Reconnecting…";
  });
  const connect = () => {
    if (!window.EventSource || !document.body.hasAttribute("data-live") || es) return;
    es = new EventSource("/events");
    es.onopen = () => { live = true; showLive(); };
    es.onerror = () => { live = false; showLive(); };
    es.addEventListener("changed", () => { clearTimeout(timer); timer = setTimeout(refresh, 300); });
  };

  // Bulk selection on the incidents table.
  const updateSelection = () => {
    const form = document.getElementById("incident-table");
    if (!form) return;
    const n = form.querySelectorAll("input[name=n]:checked").length;
    const label = form.querySelector("[data-selected]");
    const all = form.querySelectorAll("input[name=n]");
    const rows = form.querySelectorAll(".irow").length;
    if (label) label.textContent = n ? `${n} selected` : `${rows} incident${rows === 1 ? "" : "s"}`;
    form.querySelectorAll("[data-needs-selection]").forEach((b) => {
      if (b.tagName === "SUMMARY") b.closest("details").classList.toggle("off", n === 0);
      else b.disabled = n === 0;
    });
    all.forEach((c) => c.closest(".irow")?.classList.toggle("sel", c.checked));
    const sa = form.querySelector("[data-select-all]");
    if (sa) { sa.checked = n > 0 && n === all.length; sa.indeterminate = n > 0 && n < all.length; }
  };
  document.addEventListener("change", (e) => {
    if (e.target.matches("[data-select-all]")) {
      e.target.closest("form").querySelectorAll("input[name=n]").forEach((c) => { c.checked = e.target.checked; });
    }
    if (e.target.matches("[data-select-all], input[name=n]")) updateSelection();
  });

  // Copy buttons. ("Are you sure?" on destructive forms is htmx's hx-confirm.)
  // data-copy-text copies its own value, also over plain HTTP where there's
  // no clipboard API.
  const copyText = (text) => {
    if (navigator.clipboard && window.isSecureContext) return navigator.clipboard.writeText(text);
    const t = document.createElement("textarea");
    t.value = text; t.setAttribute("readonly", ""); t.style.position = "fixed"; t.style.opacity = "0";
    document.body.appendChild(t); t.select();
    const ok = document.execCommand("copy"); t.remove();
    return ok ? Promise.resolve() : Promise.reject();
  };
  document.addEventListener("click", (e) => {
    const key = e.target.closest("[data-copy-text]");
    if (key) {
      const hint = key.querySelector(".key-hint");
      copyText(key.dataset.copyText).then(() => {
        key.classList.add("copied"); if (hint) hint.textContent = "Copied";
        setTimeout(() => { key.classList.remove("copied"); if (hint) hint.textContent = "Copy"; }, 1500);
      }, () => window.prompt("Copy this:", key.dataset.copyText));
    }
    const copy = e.target.closest("[data-copy]");
    if (copy) {
      const input = document.querySelector(copy.dataset.copy);
      input.select();
      navigator.clipboard?.writeText(input.value).then(() => { copy.textContent = "Copied"; });
    }
    document.querySelectorAll("details.more[open]").forEach((d) => { if (!d.contains(e.target)) d.open = false; });
  });

  // Each rule form shows only the style picker for its chosen contact
  // method, and a Resolved rule has no When, Repeat or desktop style.
  const ruleStyles = () => document.querySelectorAll("[data-rule-form]").forEach((form) => {
    const kind = form.querySelector("select[name=target]")?.selectedOptions[0]?.dataset.kind;
    const resolved = form.querySelector("select[name=urgency]")?.value === "resolved";
    form.querySelectorAll("[data-style-for]").forEach((el) => {
      el.hidden = el.dataset.styleFor !== kind || (resolved && kind === "desktop");
      el.querySelectorAll("select").forEach((s) => { s.disabled = el.hidden; });
    });
    form.querySelectorAll("[data-not-resolved]").forEach((el) => { el.hidden = resolved; });
    form.querySelectorAll("[data-only-resolved]").forEach((el) => { el.hidden = !resolved; });
  });
  document.addEventListener("change", (e) => { if (e.target.matches("[data-rule-form] select[name=target], [data-rule-form] select[name=urgency]")) ruleStyles(); });

  // "Everything" or "Everyone" and single choices exclude each other:
  // ticking it clears the rest, and ticking one clears it.
  document.addEventListener("change", (e) => {
    const box = e.target;
    const group = box.type === "checkbox" && box.checked && box.closest("[data-all-or-some]");
    if (!group) return;
    group.querySelectorAll("input[type=checkbox]").forEach((c) => {
      if (c !== box && (box.hasAttribute("data-all") || c.hasAttribute("data-all"))) c.checked = false;
    });
  });

  // New incident: picking a service picks its default urgency, until someone
  // chooses one themselves.
  document.addEventListener("change", (e) => {
    if (e.target.matches("[data-new-incident] input[name=urgency]")) e.target.form.dataset.chosen = "1";
    if (!e.target.matches("[data-new-incident] select[name=service]") || e.target.form.dataset.chosen) return;
    const u = e.target.selectedOptions[0]?.dataset.urgency;
    const r = u && e.target.form.querySelector(`input[name=urgency][value="${u}"]`);
    if (r) r.checked = true;
  });

  // The trigger page's code tabs keep the chosen language as the examples refresh.
  const restoreLang = () => {
    const id = sessionStorage.getItem("lang");
    const r = id && document.getElementById(id);
    if (r) r.checked = true;
  };
  document.addEventListener("change", (e) => { if (e.target.matches("input[name=lang]")) sessionStorage.setItem("lang", e.target.id); });

  const init = () => { updateSelection(); ruleStyles(); restoreLang(); connect(); };
  document.addEventListener("DOMContentLoaded", init);
  document.addEventListener("htmx:afterSettle", () => { updateSelection(); ruleStyles(); restoreLang(); showLive(); });
})();
