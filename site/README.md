# `vix.run` — Official Website & Design System

Zero-build, zero-bundler static site for **`vix`** (`Vi eXpress`) at [`https://vix.run`](https://vix.run). Every page ships pure semantic HTML5, native ES modules, and scoped CSS custom properties derived directly from `crates/vix-tui/src/theme.rs` ("Obsidian Signal").

## Directory Structure

```text
site/
├── index.html             # Overview, interactive TUI workbench simulator, Agents & Git showcase
├── changelog.html         # Full engineering release ledger (v0.1.0 → v0.3.0 + v0.4.0 M8.5 flight)
├── brand.html             # "Obsidian Signal" brand & design system (CAD mark, 5-theme tokens, voice)
├── install.sh             # Multi-arch SHA-256-verified binary installer served at /install.sh
└── assets/
    ├── tokens.css         # Shared elevation, mode accents & all 5 authentic vix-tui theme scopes
    ├── chrome.css         # Shared navigation, status-bar footer, tactile keycaps & ⌘K palette
    ├── chrome.js          # Clipboard toast ([data-copy]), scroll reveal, mobile nav & ⌘K quick jump
    ├── landing.css        # Overview & feature architecture styles
    ├── landing.js         # Overview interactive tabs & section telemetry
    ├── simulator.css      # Interactive browser-based vix workbench styles
    ├── simulator.js       # Modal Vim/Agent/Git/Theme interactive workbench engine
    ├── changelog.css      # Two-column scroll-spy changelog & subsystem filter styles
    ├── brand.css          # Optical CAD stage, 5-theme swatch explorer & typography specimen styles
    └── brand/             # Pure vector SVG marks (vix-mark, vix-wordmark, vix-mark-mono, favicon, og-card)
```

## Local Preview

No Node.js, npm, or build step is required. Serve `site/` over HTTP from the repository root so ES modules (`type="module"`) resolve cleanly:

```bash
python3 -m http.server 8080 -d site
# Open http://localhost:8080
```

## Production Hosting (`https://vix.run`)

Deploy `site/` directly as the static document root on Cloudflare Pages, GitHub Pages, Vercel, or S3/CloudFront:

- **Root Installer Endpoint**: Keep `site/install.sh` published at `/install.sh` (`Content-Type: text/plain; charset=utf-8` or `application/x-sh`) with no HTML rewrite so one-line installs work out of the box:
  ```bash
  curl -fsSL https://vix.run/install.sh | sh
  ```
- **Clean Caching**: `assets/brand/*.svg`, `assets/*.css`, and `assets/*.js` are self-contained and safe to serve with `gzip`/`br` compression; set short `Cache-Control` TTLs (`max-age=300`) on `*.html` and `install.sh` so new `vix` releases propagate immediately.
- **Zero External Runtime Dependencies**: Only Google Fonts (`Inter` + `JetBrains Mono`) are loaded externally, with graceful system monospace/sans fallbacks (`ui-monospace`, `-apple-system`) if offline.
