/* ==========================================================================
   vix.run Shared Interactive Chrome — Reveal, Copy, Mobile Nav, ⌘K Quick Jump
   ========================================================================== */

export function showToast(message) {
  let toast = document.getElementById("vix-copy-toast");
  if (!toast) {
    toast = document.createElement("div");
    toast.id = "vix-copy-toast";
    toast.className = "copy-toast";
    toast.setAttribute("role", "status");
    toast.setAttribute("aria-live", "polite");
    document.body.appendChild(toast);
  }
  toast.textContent = message;
  toast.classList.add("is-visible");
  clearTimeout(toast._timer);
  toast._timer = setTimeout(() => toast.classList.remove("is-visible"), 2000);
}

export async function copyText(text, label = "Copied to clipboard") {
  try {
    await navigator.clipboard.writeText(text);
    showToast(`✓ ${label}`);
    return true;
  } catch {
    const area = document.createElement("textarea");
    area.value = text;
    area.style.position = "fixed";
    area.style.opacity = "0";
    document.body.appendChild(area);
    area.select();
    try {
      document.execCommand("copy");
      showToast(`✓ ${label}`);
    } catch {
      showToast("Copy unavailable in this context");
    }
    area.remove();
    return false;
  }
}

function initReveals() {
  const els = document.querySelectorAll(".reveal");
  if (!els.length) return;
  if (!("IntersectionObserver" in window)) {
    els.forEach((el) => el.classList.add("is-in"));
    return;
  }
  const io = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (entry.isIntersecting) {
          entry.target.classList.add("is-in");
          io.unobserve(entry.target);
        }
      }
    },
    { threshold: 0.08, rootMargin: "0px 0px -30px 0px" }
  );
  els.forEach((el) => io.observe(el));
}

function initCopyButtons() {
  document.addEventListener("click", (e) => {
    const btn = e.target.closest("[data-copy]");
    if (!btn) return;
    const text = btn.getAttribute("data-copy");
    const label = btn.getAttribute("data-copy-label") || `"${text.slice(0, 42)}${text.length > 42 ? "…" : ""}" copied`;
    copyText(text, label);
    btn.classList.add("is-copied");
    clearTimeout(btn._copyTimer);
    btn._copyTimer = setTimeout(() => btn.classList.remove("is-copied"), 1600);
  });
}

function initMobileNav() {
  const nav = document.querySelector(".site-nav");
  const burger = document.querySelector(".nav-burger");
  if (!nav || !burger) return;
  burger.addEventListener("click", () => {
    const open = nav.classList.toggle("is-open");
    burger.setAttribute("aria-expanded", String(open));
  });
  nav.querySelectorAll(".site-nav__link").forEach((link) => {
    link.addEventListener("click", () => {
      nav.classList.remove("is-open");
      burger.setAttribute("aria-expanded", "false");
    });
  });
}

function initCommandPalette() {
  const items = [
    { badge: "INSTALL", title: "Copy curl -fsSL https://vix.run/install.sh | sh", hint: "↵ copy", action: () => copyText("curl -fsSL https://vix.run/install.sh | sh", "Install command copied") },
    { badge: "CARGO", title: "Copy cargo install --git https://github.com/danielnadar75/vix.git vix", hint: "↵ copy", action: () => copyText("cargo install --git https://github.com/danielnadar75/vix.git vix", "Cargo install copied") },
    { badge: "UPDATE", title: "Copy vix --update", hint: "↵ copy", action: () => copyText("vix --update", "vix --update copied") },
    { badge: "NAV", title: "Overview & Interactive Workbench", hint: "index.html", href: "index.html" },
    { badge: "M8a", title: "Agent & Terminal Buffers (<leader>a, OSC 7501, Vi Copy Mode)", hint: "#agents", href: "index.html#agents" },
    { badge: "M7.2", title: "Git Paired Workbench & vix review CLI", hint: "#git-review", href: "index.html#git-review" },
    { badge: "CORE", title: "Composable Vim Grammar, 11 Languages & :perf", hint: "#craft", href: "index.html#craft" },
    { badge: "ROADMAP", title: "Horizon: v0.4.0 Unified Search (<leader>fg) & MCP Daemon", hint: "#roadmap", href: "index.html#roadmap" },
    { badge: "PAGE", title: "Engineering Changelog (v0.1.0 → v0.3.0)", hint: "changelog.html", href: "changelog.html" },
    { badge: "PAGE", title: "Brand & Design System (Mark, Palettes, Tokens)", hint: "brand.html", href: "brand.html" },
    { badge: "EXT", title: "GitHub Repository (danielnadar75/vix)", hint: "github.com ↗", href: "https://github.com/danielnadar75/vix", external: true },
  ];

  const backdrop = document.createElement("div");
  backdrop.className = "cmdk-backdrop";
  backdrop.hidden = true;
  backdrop.innerHTML = `
    <div class="cmdk-modal" role="dialog" aria-modal="true" aria-label="vix Quick Jump Picker">
      <div class="cmdk-head">
        <span>╭─ Quick Jump &amp; Actions (${items.length}/${items.length})</span>
        <span>Enter: run · Esc: close</span>
      </div>
      <div class="cmdk-input-row">
        <span class="cmdk-prompt">&gt;</span>
        <input class="cmdk-input" type="text" placeholder="Filter pages, sections, or copy install commands…" autocomplete="off" spellcheck="false" />
      </div>
      <div class="cmdk-list" role="listbox"></div>
    </div>
  `;
  document.body.appendChild(backdrop);

  const input = backdrop.querySelector(".cmdk-input");
  const listEl = backdrop.querySelector(".cmdk-list");
  const headCount = backdrop.querySelector(".cmdk-head span:first-child");
  let filtered = [...items];
  let sel = 0;

  function renderList() {
    headCount.textContent = `╭─ Quick Jump & Actions (${filtered.length}/${items.length})`;
    if (!filtered.length) {
      listEl.innerHTML = `<div style="padding:14px;color:var(--fg-3);font-size:12.5px">No matching commands</div>`;
      return;
    }
    listEl.innerHTML = filtered
      .map(
        (it, idx) => `
        <button type="button" class="cmdk-item ${idx === sel ? "is-selected" : ""}" data-idx="${idx}">
          <span class="cmdk-item__badge">${it.badge}</span>
          <span>${it.title}</span>
          <span class="cmdk-item__hint">${it.hint}</span>
        </button>`
      )
      .join("");
  }

  function executeItem(it) {
    if (!it) return;
    close();
    if (it.action) {
      it.action();
    } else if (it.external) {
      window.open(it.href, "_blank", "noopener");
    } else if (it.href) {
      window.location.href = it.href;
    }
  }

  function open() {
    backdrop.hidden = false;
    input.value = "";
    filtered = [...items];
    sel = 0;
    renderList();
    requestAnimationFrame(() => input.focus());
  }

  function close() {
    backdrop.hidden = true;
  }

  document.querySelectorAll("[data-open-cmdk]").forEach((btn) => {
    btn.addEventListener("click", open);
  });

  backdrop.addEventListener("click", (e) => {
    if (e.target === backdrop) close();
    const row = e.target.closest(".cmdk-item");
    if (row) executeItem(filtered[Number(row.dataset.idx)]);
  });

  input.addEventListener("input", () => {
    const q = input.value.trim().toLowerCase();
    filtered = q
      ? items.filter((it) => `${it.badge} ${it.title} ${it.hint}`.toLowerCase().includes(q))
      : [...items];
    sel = 0;
    renderList();
  });

  window.addEventListener("keydown", (e) => {
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
      e.preventDefault();
      backdrop.hidden ? open() : close();
      return;
    }
    if (!backdrop.hidden) {
      if (e.key === "Escape") {
        e.preventDefault();
        close();
      } else if (e.key === "ArrowDown" || (e.ctrlKey && e.key === "n")) {
        e.preventDefault();
        if (filtered.length) sel = (sel + 1) % filtered.length;
        renderList();
      } else if (e.key === "ArrowUp" || (e.ctrlKey && e.key === "p")) {
        e.preventDefault();
        if (filtered.length) sel = (sel - 1 + filtered.length) % filtered.length;
        renderList();
      } else if (e.key === "Enter") {
        e.preventDefault();
        executeItem(filtered[sel]);
      }
    }
  });
}

document.addEventListener("DOMContentLoaded", () => {
  initReveals();
  initCopyButtons();
  initMobileNav();
  initCommandPalette();
});
