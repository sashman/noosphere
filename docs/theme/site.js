// The docs' title: the mark and the name, linking back to the overview at
// the site's root (one level above the docs).
(function () {
  "use strict";
  function home() {
    var title = document.querySelector("#mdbook-menu-bar .menu-title");
    if (!title || title.querySelector("a")) return;
    var root = typeof path_to_root === "string" ? path_to_root : "";
    var a = document.createElement("a");
    a.className = "site-home";
    a.href = root + "../";
    a.title = "Noosphere overview";
    var img = document.createElement("img");
    img.src = root + "theme/favicon.svg";
    img.alt = "";
    img.width = 22;
    img.height = 22;
    var name = document.createElement("span");
    name.textContent = title.textContent.trim() || "Noosphere";
    a.append(img, name);
    title.replaceChildren(a);
  }
  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", home);
  } else {
    home();
  }
})();
