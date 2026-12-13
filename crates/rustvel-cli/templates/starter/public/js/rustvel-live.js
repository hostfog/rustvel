// Rustvel Live: runs live components' actions on the server and swaps in the new HTML.
// Load it once in the layout: <script src="/js/rustvel-live.js" defer></script>
//
//   live:click="save"          live:click="remove(3)"        live:submit="save" (on a form)
//   live:model="title"         sent with the next action
//   live:model.instant="search"   sent as you type

(function () {
  "use strict";

  const cookie = (name) => decodeURIComponent((document.cookie.match("(^|; )" + name + "=([^;]*)") || [])[2] || "");
  const pending = new WeakMap();
  let timer;

  // `remove(3, "a")` → ["remove", [3, "a"]]
  function parse(expression) {
    const match = expression.trim().match(/^([\w.]+)\s*(?:\((.*)\))?$/);
    if (!match) return [expression.trim(), []];
    let args = [];
    if (match[2] && match[2].trim()) {
      try {
        args = JSON.parse("[" + match[2].replace(/'/g, '"') + "]");
      } catch {
        args = [match[2]];
      }
    }
    return [match[1], args];
  }

  function value(input) {
    if (input.type === "checkbox") return input.checked;
    if (input.type === "number" || input.type === "range") return input.value === "" ? null : Number(input.value);
    return input.value;
  }

  async function send(root, action, args) {
    const updates = pending.get(root) || {};
    pending.delete(root);
    root.setAttribute("aria-busy", "true");
    try {
      const res = await fetch("/live", {
        method: "POST",
        headers: { "content-type": "application/json", accept: "application/json", "x-xsrf-token": cookie("XSRF-TOKEN") },
        body: JSON.stringify({
          component: root.dataset.live,
          state: root.dataset.state,
          signature: root.dataset.signature,
          updates,
          action,
          args: args.length === 1 ? args[0] : args,
        }),
      });
      if (!res.ok) throw new Error("live update failed: " + res.status);
      const reply = await res.json();
      const focused = document.activeElement && root.contains(document.activeElement) ? document.activeElement.getAttribute("live:model") : null;
      root.innerHTML = reply.html;
      root.dataset.state = reply.state;
      root.dataset.signature = reply.signature;
      if (focused) {
        const again = root.querySelector(`[live\\:model="${focused}"], [live\\:model\\.instant="${focused}"]`);
        if (again) {
          again.focus();
          if (again.setSelectionRange && typeof again.value === "string") again.setSelectionRange(again.value.length, again.value.length);
        }
      }
    } catch (err) {
      console.error(err);
    } finally {
      root.removeAttribute("aria-busy");
    }
  }

  document.addEventListener("click", (e) => {
    const target = e.target.closest("[live\\:click]");
    const root = target && target.closest("[data-live]");
    if (!root) return;
    e.preventDefault();
    const [action, args] = parse(target.getAttribute("live:click"));
    send(root, action, args);
  });

  document.addEventListener("submit", (e) => {
    const form = e.target.closest("[live\\:submit]");
    const root = form && form.closest("[data-live]");
    if (!root) return;
    e.preventDefault();
    const [action, args] = parse(form.getAttribute("live:submit"));
    send(root, action, args);
  });

  document.addEventListener("input", (e) => {
    const input = e.target;
    const field = input.getAttribute("live:model") || input.getAttribute("live:model.instant");
    const root = field && input.closest("[data-live]");
    if (!root) return;
    const updates = pending.get(root) || {};
    updates[field] = value(input);
    pending.set(root, updates);
    if (input.hasAttribute("live:model.instant")) {
      clearTimeout(timer);
      timer = setTimeout(() => send(root, "", []), 250);
    }
  });
})();
