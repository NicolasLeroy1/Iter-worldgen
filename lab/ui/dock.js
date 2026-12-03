// Resizable workbench docks, collapse toggles, theme switching, and editor shortcuts.

const LAYOUT_KEY = "iter-studio-layout-v1";
const THEME_KEY = "iter-studio-theme";

const LIMITS = {
  left: { varName: "--left-w", min: 210, max: 440, fallback: 268 },
  right: { varName: "--right-w", min: 250, max: 480, fallback: 316 },
  bottom: { varName: "--bottom-h", min: 92, max: 320, fallback: 158 },
};

function readJson(key) {
  try {
    const raw = localStorage.getItem(key);
    return raw ? JSON.parse(raw) : null;
  } catch {
    return null;
  }
}

function writeJson(key, value) {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // Ignore storage quota or private-mode failures.
  }
}

function readString(key) {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function writeString(key, value) {
  try {
    localStorage.setItem(key, value);
  } catch {
    // Ignore storage quota or private-mode failures.
  }
}

export function mountDock(workspace, { onResize, onThemeChange, onShortcut } = {}) {
  const layout = {
    left: LIMITS.left.fallback,
    right: LIMITS.right.fallback,
    bottom: LIMITS.bottom.fallback,
    hideLeft: false,
    hideRight: false,
    hideBottom: false,
    ...(readJson(LAYOUT_KEY) || {}),
  };

  function clampDim(key, value) {
    const { min, max, fallback } = LIMITS[key];
    return Number.isFinite(value) ? Math.max(min, Math.min(max, Math.round(value))) : fallback;
  }

  function applyLayout() {
    for (const key of ["left", "right", "bottom"]) {
      layout[key] = clampDim(key, layout[key]);
      workspace.style.setProperty(LIMITS[key].varName, layout[key] + "px");
    }
    workspace.classList.toggle("hide-left", Boolean(layout.hideLeft));
    workspace.classList.toggle("hide-right", Boolean(layout.hideRight));
    workspace.classList.toggle("hide-bottom", Boolean(layout.hideBottom));
    const pairs = [
      ["toggle-left-dock", !layout.hideLeft],
      ["toggle-right-dock", !layout.hideRight],
      ["toggle-bottom-dock", !layout.hideBottom],
    ];
    for (const [id, visible] of pairs) {
      const btn = document.getElementById(id);
      if (btn) btn.setAttribute("aria-pressed", String(visible));
    }
  }

  function persistLayout() {
    writeJson(LAYOUT_KEY, layout);
    onResize?.();
  }

  function togglePanel(which) {
    if (which === "left") layout.hideLeft = !layout.hideLeft;
    else if (which === "right") layout.hideRight = !layout.hideRight;
    else if (which === "bottom") layout.hideBottom = !layout.hideBottom;
    applyLayout();
    persistLayout();
  }

  applyLayout();

  for (const [id, which] of [
    ["toggle-left-dock", "left"],
    ["toggle-right-dock", "right"],
    ["toggle-bottom-dock", "bottom"],
  ]) {
    const btn = document.getElementById(id);
    if (btn) btn.addEventListener("click", () => togglePanel(which));
  }

  for (const splitter of workspace.querySelectorAll(".studio-splitter[data-split]")) {
    const which = splitter.dataset.split;
    if (!LIMITS[which]) continue;

    splitter.addEventListener("dblclick", () => {
      layout[which] = LIMITS[which].fallback;
      applyLayout();
      persistLayout();
    });

    splitter.addEventListener("pointerdown", e => {
      if (e.button !== 0) return;
      e.preventDefault();
      splitter.setPointerCapture(e.pointerId);
      splitter.classList.add("is-dragging");
      const startX = e.clientX;
      const startY = e.clientY;
      const startVal = layout[which];

      const onMove = ev => {
        const dx = ev.clientX - startX;
        const dy = ev.clientY - startY;
        const next = which === "left"
          ? startVal + dx
          : which === "right"
            ? startVal - dx
            : startVal - dy;
        layout[which] = clampDim(which, next);
        workspace.style.setProperty(LIMITS[which].varName, layout[which] + "px");
        onResize?.();
      };

      const onUp = () => {
        splitter.classList.remove("is-dragging");
        splitter.removeEventListener("pointermove", onMove);
        splitter.removeEventListener("pointerup", onUp);
        splitter.removeEventListener("pointercancel", onUp);
        persistLayout();
      };

      splitter.addEventListener("pointermove", onMove);
      splitter.addEventListener("pointerup", onUp);
      splitter.addEventListener("pointercancel", onUp);
    });
  }

  // Theme management ("dark" studio default, optional "light" theme)
  const themeButton = document.getElementById("project-theme-toggle");
  function applyTheme(theme) {
    const resolved = theme === "light" ? "light" : "dark";
    document.documentElement.dataset.theme = resolved;
    if (themeButton) {
      themeButton.setAttribute("aria-pressed", String(resolved === "light"));
      themeButton.textContent = resolved === "light" ? "☀ Clair" : "☾ Sombre";
      themeButton.title = resolved === "light" ? "Passer au thème sombre" : "Passer au thème clair";
    }
    return resolved;
  }

  const initialTheme = applyTheme(readString(THEME_KEY) || document.documentElement.dataset.theme || "dark");
  if (themeButton) {
    themeButton.addEventListener("click", () => {
      const next = document.documentElement.dataset.theme === "light" ? "dark" : "light";
      applyTheme(next);
      writeString(THEME_KEY, next);
      onThemeChange?.(next);
    });
  }

  // Shortcuts help modal
  const shortcutsDialog = document.getElementById("project-shortcuts-dialog");
  const openShortcuts = document.getElementById("project-shortcuts-open");
  const closeShortcuts = document.getElementById("project-shortcuts-close");
  function toggleShortcuts() {
    if (!shortcutsDialog) return;
    if (shortcutsDialog.open) shortcutsDialog.close();
    else shortcutsDialog.showModal();
  }
  if (openShortcuts && shortcutsDialog) openShortcuts.addEventListener("click", toggleShortcuts);
  if (closeShortcuts && shortcutsDialog) closeShortcuts.addEventListener("click", () => shortcutsDialog.close());

  // Global non-text-input workstation shortcuts
  const views = ["map", "3d", "caves", "voxels", "section"];
  document.addEventListener("keydown", e => {
    if (document.querySelector("dialog[open]")) {
      if (e.key === "Escape" && shortcutsDialog?.open) shortcutsDialog.close();
      return;
    }
    const target = e.target;
    const isInput = target?.matches?.("input, textarea, select, [contenteditable=true]");
    if ((e.metaKey || e.ctrlKey) && !e.altKey) {
      const lower = e.key.toLowerCase();
      if (!isInput && lower === "b") {
        e.preventDefault();
        togglePanel("left");
      } else if (!isInput && lower === "i") {
        e.preventDefault();
        togglePanel("right");
      } else if (!isInput && lower === "j") {
        e.preventDefault();
        togglePanel("bottom");
      }
      return;
    }
    if (isInput || e.altKey) return;

    if (e.key === " ") {
      e.preventDefault();
      onShortcut?.("play");
    } else if (e.key === "[") {
      e.preventDefault();
      onShortcut?.("step", e.shiftKey ? -5 : -1);
    } else if (e.key === "]") {
      e.preventDefault();
      onShortcut?.("step", e.shiftKey ? 5 : 1);
    } else if (e.key >= "1" && e.key <= "5") {
      e.preventDefault();
      onShortcut?.("view", views[Number(e.key) - 1]);
    } else if (e.key === "f" || e.key === "F") {
      e.preventDefault();
      onShortcut?.("frame");
    } else if (e.key === "b" || e.key === "B") {
      e.preventDefault();
      onShortcut?.("brush");
    } else if (e.key === "?") {
      e.preventDefault();
      toggleShortcuts();
    }
  });

  return {
    theme: initialTheme,
    togglePanel,
  };
}
