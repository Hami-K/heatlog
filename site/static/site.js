// Theme toggle, copy buttons and the docs search. No libraries.
(function () {
  var root = document.documentElement;
  var system = window.matchMedia("(prefers-color-scheme: dark)");
  var current = function () { return root.dataset.theme || (system.matches ? "dark" : "light"); };

  document.querySelector(".theme").addEventListener("click", function () {
    var next = current() === "dark" ? "light" : "dark";
    root.classList.add("theme-anim");
    root.dataset.theme = next;
    try {
      // Picking what the system already shows goes back to following the system.
      if (next === (system.matches ? "dark" : "light")) localStorage.removeItem("theme");
      else localStorage.setItem("theme", next);
    } catch (e) {}
    setTimeout(function () { root.classList.remove("theme-anim"); }, 350);
  });

  // Close the phone menu when a tap lands outside it.
  var menu = document.querySelector(".menu");
  document.addEventListener("click", function (e) {
    if (menu.open && !menu.contains(e.target)) menu.open = false;
  });

  document.querySelectorAll(".copy").forEach(function (btn) {
    btn.addEventListener("click", function () {
      var text = btn.parentNode.querySelector("code").textContent;
      navigator.clipboard.writeText(text).then(function () {
        btn.classList.add("done");
        btn.setAttribute("aria-label", "Copied");
        setTimeout(function () { btn.classList.remove("done"); btn.setAttribute("aria-label", "Copy the command"); }, 1500);
      });
    });
  });

  var input = document.querySelector(".search input");
  if (!input) return;
  var list = document.querySelector(".results");
  var index = null;

  function load() {
    if (index) return Promise.resolve(index);
    return fetch(input.dataset.index).then(function (r) { return r.json(); }).then(function (d) { return (index = d); });
  }

  function el(tag, text) { var e = document.createElement(tag); if (text) e.textContent = text; return e; }

  // A short excerpt around the first hit, with the matched words marked.
  function snippet(text, words) {
    var lower = text.toLowerCase(), at = lower.indexOf(words[0]);
    var start = at > 40 ? text.indexOf(" ", at - 40) + 1 : 0, part = text.slice(start, start + 140);
    var span = el("span"), re = new RegExp("(" + words.map(function (w) { return w.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"); }).join("|") + ")", "gi");
    (start ? "…" : "").concat(part, "…").split(re).forEach(function (bit, i) {
      span.appendChild(i % 2 ? el("mark", bit) : document.createTextNode(bit));
    });
    return span;
  }

  function search() {
    var q = input.value.trim().toLowerCase();
    list.replaceChildren();
    if (q.length < 2) { list.hidden = true; return; }
    var words = q.split(/\s+/);
    load().then(function (docs) {
      var hits = docs.map(function (d) {
        var hay = (d.t + " " + d.x).toLowerCase();
        if (!words.every(function (w) { return hay.indexOf(w) >= 0; })) return null;
        var score = words.reduce(function (s, w) { return s + (d.t.toLowerCase().indexOf(w) >= 0 ? 10 : 0) + hay.split(w).length; }, 0);
        return { d: d, score: score };
      }).filter(Boolean).sort(function (a, b) { return b.score - a.score; }).slice(0, 6);
      list.replaceChildren();
      if (!hits.length) { var li = el("li", "Nothing matches"); li.className = "none"; list.appendChild(li); }
      hits.forEach(function (h) {
        var a = el("a"), li = el("li");
        a.href = h.d.u + "#:~:text=" + encodeURIComponent(words[0]);
        a.appendChild(el("b", h.d.t));
        var inText = h.d.x.toLowerCase().indexOf(words[0]) >= 0;
        if (inText) a.appendChild(snippet(h.d.x, words));
        li.appendChild(a);
        list.appendChild(li);
      });
      list.hidden = false;
    });
  }

  input.addEventListener("input", search);
  input.addEventListener("focus", load, { once: true });
  input.addEventListener("keydown", function (e) {
    if (e.key === "Escape") { input.value = ""; search(); }
    if (e.key === "Enter") { var first = list.querySelector("a"); if (first) first.click(); }
  });
})();
