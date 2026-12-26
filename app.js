(() => {
  const REPO = "Paradox-ultra/Music-Ultra";
  const RELEASES_URL = `https://github.com/${REPO}/releases`;
  const API_ALL = `https://api.github.com/repos/${REPO}/releases?per_page=100`;
  const API_LATEST = `https://api.github.com/repos/${REPO}/releases/latest`;

  // Sticky header border on scroll
  const header = document.getElementById("site-header");
  const onScroll = () => {
    if (header) header.classList.toggle("scrolled", window.scrollY > 12);
  };
  window.addEventListener("scroll", onScroll, { passive: true });
  onScroll();

  // Accessible mobile menu
  const menuToggle = document.getElementById("menu-toggle");
  const mobileMenu = document.getElementById("mobile-menu");
  if (menuToggle && mobileMenu) {
    const closeMenu = () => {
      mobileMenu.hidden = true;
      menuToggle.setAttribute("aria-expanded", "false");
    };
    menuToggle.addEventListener("click", () => {
      const next = mobileMenu.hidden;
      mobileMenu.hidden = !next;
      menuToggle.setAttribute("aria-expanded", String(next));
    });
    mobileMenu.querySelectorAll("a").forEach((link) => {
      link.addEventListener("click", closeMenu);
    });
  }

  // Helpers
  const formatBytes = (bytes) => {
    if (!Number.isFinite(bytes) || bytes <= 0) return "—";
    const mb = bytes / (1024 * 1024);
    return `${mb.toFixed(1)} MB`;
  };

  const formatDate = (iso) => {
    if (!iso) return "—";
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return "—";
    return d.toLocaleDateString(undefined, { year: "numeric", month: "short", day: "numeric" });
  };

  const setText = (id, value) => {
    const el = document.getElementById(id);
    if (el) el.textContent = value;
  };

  const escapeHtml = (str) =>
    str
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;");

  const renderReleaseNotes = (markdown) => {
    const container = document.getElementById("release-notes");
    if (!container) return;
    if (!markdown || !markdown.trim()) {
      container.textContent = "See GitHub Releases for full details.";
      return;
    }
    const bullets = markdown
      .split(/\r?\n/)
      .map((line) => line.trim())
      .filter((line) => line.startsWith("- "))
      .slice(0, 6)
      .map((line) => {
        const clean = escapeHtml(line.slice(2)).replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>").replace(/`([^`]+)`/g, "<code>$1</code>");
        return `<li>${clean}</li>`;
      });
    if (bullets.length > 0) {
      container.innerHTML = `<ul>${bullets.join("")}</ul>`;
    } else {
      const firstLine = markdown.split(/\r?\n/).find((l) => l.trim() && !l.trim().startsWith("#")) || "";
      container.textContent = firstLine.trim() || "See GitHub Releases for full details.";
    }
  };

  const animateCount = (el, target) => {
    if (!el || !Number.isFinite(target)) return;
    const reduced = window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    if (reduced || target <= 0) {
      el.textContent = target.toLocaleString();
      return;
    }
    const start = performance.now();
    const duration = 650;
    const tick = (now) => {
      const t = Math.min(1, (now - start) / duration);
      const eased = 1 - Math.pow(1 - t, 3);
      el.textContent = Math.round(target * eased).toLocaleString();
      if (t < 1) requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  };

  // Fetch live GitHub Releases data (auto-updates whenever a new release is published)
  const loadReleases = async () => {
    try {
      const [latestRes, allRes] = await Promise.all([
        fetch(API_LATEST, { headers: { Accept: "application/vnd.github+json" } }),
        fetch(API_ALL, { headers: { Accept: "application/vnd.github+json" } }),
      ]);

      let latest = null;
      if (latestRes.ok) latest = await latestRes.json();

      let totalDownloads = 0;
      let windowsRelease = null;
      if (allRes.ok) {
        const all = await allRes.json();
        if (Array.isArray(all)) {
          if (!latest && all.length > 0) latest = all[0];
          windowsRelease = all.find(
            (rel) =>
              (rel.tag_name && rel.tag_name.toLowerCase().startsWith("windows-")) ||
              (Array.isArray(rel.assets) &&
                rel.assets.some((a) => a.name && a.name.toLowerCase().endsWith(".exe")))
          ) || null;
          for (const rel of all) {
            if (!Array.isArray(rel.assets)) continue;
            for (const asset of rel.assets) {
              if (typeof asset.download_count === "number") {
                totalDownloads += asset.download_count;
              }
            }
          }
        }
      }

      if (windowsRelease) {
        const winTag = windowsRelease.tag_name || windowsRelease.name || "windows-v1.0.0";
        const exeAsset = Array.isArray(windowsRelease.assets)
          ? windowsRelease.assets.find((a) => a.name && a.name.toLowerCase().endsWith(".exe"))
          : null;
        const winUrl = exeAsset?.browser_download_url || windowsRelease.html_url || RELEASES_URL;
        setText("win-version", winTag);
        setText("win-filename", exeAsset ? exeAsset.name : "MusicUltra-Windows-x64.exe");
        setText("win-size", exeAsset ? formatBytes(exeAsset.size) : "—");
        setText("win-date", formatDate(windowsRelease.published_at || windowsRelease.created_at));
        const winBtn = document.getElementById("win-download-btn");
        if (winBtn) {
          winBtn.setAttribute("href", winUrl);
          if (exeAsset) winBtn.setAttribute("download", exeAsset.name);
        }
        const winRelLink = document.getElementById("win-release-link");
        if (winRelLink && windowsRelease.html_url) {
          winRelLink.setAttribute("href", windowsRelease.html_url);
        }
        setText(
          "win-status",
          `Synced live from GitHub Releases (${winTag}) · Unsigned x64 EXE · ARM64 pending MSVC ARM64 Build Tools.`
        );
      }

      if (totalDownloads >= 0 && (allRes.ok || latestRes.ok)) {
        const heroCount = document.getElementById("live-download-count");
        const statCount = document.getElementById("stat-downloads");
        animateCount(heroCount, totalDownloads);
        animateCount(statCount, totalDownloads);
      }

      if (latest) {
        const tag = latest.tag_name || latest.name || "Latest";
        const apkAsset = Array.isArray(latest.assets)
          ? latest.assets.find((a) => a.name && a.name.toLowerCase().endsWith(".apk"))
          : null;
        const downloadUrl = apkAsset?.browser_download_url || latest.html_url || RELEASES_URL;
        const sizeLabel = apkAsset ? formatBytes(apkAsset.size) : "—";
        const dateLabel = formatDate(latest.published_at || latest.created_at);

        setText("hero-version", `${tag} · Latest Release`);
        setText("stat-version", tag);
        setText("stat-size", sizeLabel);
        setText("stat-date", dateLabel);
        setText("dl-version", tag);
        setText("dl-filename", apkAsset ? apkAsset.name : "Latest release");
        setText("dl-size", sizeLabel);
        setText("dl-date", dateLabel);
        setText("download-status", `Synced live from GitHub Releases (${tag}).`);

        document.querySelectorAll(".js-download-link").forEach((link) => {
          link.setAttribute("href", downloadUrl);
          if (apkAsset) link.setAttribute("download", apkAsset.name);
        });

        renderReleaseNotes(latest.body || "");
      }
    } catch {
      // Graceful fallback if GitHub API is temporarily unreachable/rate-limited
      setText("hero-version", "Latest release on GitHub");
      setText("dl-version", "Latest");
      setText("download-status", "Could not reach GitHub API right now — button opens the latest release page.");
      document.querySelectorAll(".js-download-link").forEach((link) => {
        link.setAttribute("href", `${RELEASES_URL}/latest`);
      });
    }
  };

  loadReleases();
})();
