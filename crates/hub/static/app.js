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
  const connect = () => {
    if (!window.EventSource || !document.body.hasAttribute("data-live") || es) return;
    es = new EventSource("/events");
    es.addEventListener("changed", () => { clearTimeout(timer); timer = setTimeout(refresh, 300); });
  };

  // Bulk selection on the incidents table.
  const updateSelection = () => {
    const form = document.getElementById("incident-table");
    if (!form) return;
    const n = form.querySelectorAll("input[name=n]:checked").length;
    const label = form.querySelector("[data-selected]");
    if (label) label.textContent = n ? `${n} selected` : "Select incidents to act on them";
    form.querySelectorAll("[data-needs-selection]").forEach((b) => { b.disabled = n === 0; });
    form.querySelectorAll("input[name=n]").forEach((c) => c.closest("tr").classList.toggle("sel", c.checked));
  };
  document.addEventListener("change", (e) => {
    if (e.target.matches("[data-select-all]")) {
      e.target.closest("form").querySelectorAll("input[name=n]").forEach((c) => { c.checked = e.target.checked; });
    }
    if (e.target.matches("[data-select-all], input[name=n]")) updateSelection();
  });

  // Copy buttons. ("Are you sure?" on destructive forms is htmx's hx-confirm.)
  document.addEventListener("click", (e) => {
    const copy = e.target.closest("[data-copy]");
    if (copy) {
      const input = document.querySelector(copy.dataset.copy);
      input.select();
      navigator.clipboard?.writeText(input.value).then(() => { copy.textContent = "Copied"; });
    }
    document.querySelectorAll("details.more[open]").forEach((d) => { if (!d.contains(e.target)) d.open = false; });
  });

  // The rule form shows only the style picker for the chosen contact method.
  const ruleStyles = () => {
    const target = document.querySelector("[data-rule-form] select[name=target]");
    if (!target) return;
    const kind = target.selectedOptions[0]?.dataset.kind;
    document.querySelectorAll("[data-style-for]").forEach((el) => { el.hidden = el.dataset.styleFor !== kind; });
  };
  document.addEventListener("change", (e) => { if (e.target.matches("[data-rule-form] select[name=target]")) ruleStyles(); });

  // The trigger page's code tabs keep the chosen language as the examples refresh.
  const restoreLang = () => {
    const id = sessionStorage.getItem("lang");
    const r = id && document.getElementById(id);
    if (r) r.checked = true;
  };
  document.addEventListener("change", (e) => { if (e.target.matches("input[name=lang]")) sessionStorage.setItem("lang", e.target.id); });

  const init = () => { updateSelection(); ruleStyles(); restoreLang(); connect(); };
  document.addEventListener("DOMContentLoaded", init);
  document.addEventListener("htmx:afterSettle", () => { updateSelection(); ruleStyles(); restoreLang(); });
})();
