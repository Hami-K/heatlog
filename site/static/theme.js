// Runs before the page draws, so a chosen theme never flashes the other one.
// With no choice saved, CSS follows the system setting.
try {
  var t = localStorage.getItem("theme");
  if (t === "dark" || t === "light") document.documentElement.dataset.theme = t;
} catch (e) {}
