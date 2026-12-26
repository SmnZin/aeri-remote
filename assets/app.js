    (() => {
      const TOKEN_KEY = "aeri_remote_token";
      const OLED_KEY = "aeri_remote_oled";

      const $ = (id) => document.getElementById(id);

      const els = {
        ambient: $("ambient"),
        statusDot: $("statusDot"),
        statusText: $("statusText"),
        oledBtn: $("oledBtn"),
        offlineView: $("offlineView"),
        offlineTitle: $("offlineTitle"),
        offlineDesc: $("offlineDesc"),
        aeriSteps: $("aeriSteps"),
        nowView: $("nowView"),
        retryBtn: $("retryBtn"),
        coverImg: $("coverImg"),
        coverPlaceholder: $("coverPlaceholder"),
        trackTitle: $("trackTitle"),
        trackArtist: $("trackArtist"),
        trackAlbum: $("trackAlbum"),
        tagGenreBtn: $("tagGenreBtn"),
        likeBtn: $("likeBtn"),
        dislikeBtn: $("dislikeBtn"),
        seekRange: $("seekRange"),
        timePos: $("timePos"),
        timeDur: $("timeDur"),
        back10Btn: $("back10Btn"),
        fwd10Btn: $("fwd10Btn"),
        randomBtn: $("randomBtn"),
        randomSub: $("randomSub"),
        vinylLabelStop1: $("vinylLabelStop1"),
        vinylLabelStop2: $("vinylLabelStop2"),
        shuffleBtn: $("shuffleBtn"),
        prevBtn: $("prevBtn"),
        playBtn: $("playBtn"),
        playIcon: $("playIcon"),
        pauseIcon: $("pauseIcon"),
        nextBtn: $("nextBtn"),
        repeatBtn: $("repeatBtn"),
        repeatOneBadge: $("repeatOneBadge"),
        muteBtn: $("muteBtn"),
        volIcon: $("volIcon"),
        muteIcon: $("muteIcon"),
        volDownBtn: $("volDownBtn"),
        volUpBtn: $("volUpBtn"),
        volRange: $("volRange"),
        volPct: $("volPct"),
        queuePeek: $("queuePeek"),
        queuePeekNext: $("queuePeekNext"),
        queuePeekCount: $("queuePeekCount"),
        queueBackdrop: $("queueBackdrop"),
        queueDrawer: $("queueDrawer"),
        queueDrawerTop: $("queueDrawerTop"),
        miniCoverImg: $("miniCoverImg"),
        miniTrackTitle: $("miniTrackTitle"),
        miniTrackArtist: $("miniTrackArtist"),
        miniPlayBtn: $("miniPlayBtn"),
        miniPlayIcon: $("miniPlayIcon"),
        miniPauseIcon: $("miniPauseIcon"),
        closeQueueBtn: $("closeQueueBtn"),
        enqueueInput: $("enqueueInput"),
        enqueueNextBtn: $("enqueueNextBtn"),
        enqueueEndBtn: $("enqueueEndBtn"),
        queueCount: $("queueCount"),
        queueList: $("queueList"),
        toast: $("toast"),
        authModal: $("authModal"),
        authForm: $("authForm"),
        tokenInput: $("tokenInput"),
        authErr: $("authErr"),
        wheelOverlay: $("wheelOverlay"),
        wheelStage: $("wheelStage"),
        wheelSvg: $("wheelSvg"),
        wheelHub: $("wheelHub"),
        wheelHubTitle: $("wheelHubTitle"),
        wheelHubSub: $("wheelHubSub"),
        genreSheet: $("genreSheet"),
        closeGenreSheetBtn: $("closeGenreSheetBtn"),
        genreSheetSub: $("genreSheetSub"),
        genreList: $("genreList"),
        newGenreName: $("newGenreName"),
        createGenreBtn: $("createGenreBtn"),
        colorPicker: $("colorPicker"),
        historyStatus: $("historyStatus"),
      };

      // Token handling: keep ?token= in Safari so "Add to Home Screen" saves it;
      // only clean the URL once running inside the installed standalone PWA.
      const manifestLink = $("manifestLink");
      const isStandalone =
        (window.matchMedia && window.matchMedia("(display-mode: standalone)").matches) ||
        window.navigator.standalone === true;

      function syncManifestToken(tok) {
        if (!manifestLink) return;
        manifestLink.href = tok
          ? `/manifest.webmanifest?token=${encodeURIComponent(tok)}`
          : "/manifest.webmanifest";
      }

      const params = new URLSearchParams(window.location.search);
      const urlToken = params.get("token");
      if (urlToken) {
        localStorage.setItem(TOKEN_KEY, urlToken);
        if (isStandalone) {
          params.delete("token");
          const cleanQuery = params.toString();
          const cleanUrl = window.location.pathname + (cleanQuery ? `?${cleanQuery}` : "") + window.location.hash;
          window.history.replaceState({}, "", cleanUrl);
        }
      }

      let token = urlToken || localStorage.getItem(TOKEN_KEY) || "";
      if (token) {
        syncManifestToken(token);
      }

      let queueOpen = false;
      let ws = null;
      let reconnectTimer = null;
      let backoffMs = 500;
      let bridgeConnected = false;
      let state = null;
      let localPos = 0;
      let lastTickAt = Date.now();
      let isSeeking = false;
      let isVolDragging = false;
      let lastNonZeroVol = 0.7;
      let volThrottleTimer = null;
      let toastTimer = null;
      let currentCoverUrl = "";
      let currentTrackId = "";
      let lastPrevTapAt = 0;

      // Queue & drag-and-drop state
      let lastQueueKey = "";
      let renderedQueue = [];
      let isDraggingQueue = false;
      let pendingQueueItems = null;

      function vibrate(ms) {
        if (typeof navigator !== "undefined" && typeof navigator.vibrate === "function") {
          try { navigator.vibrate(ms); } catch {}
        }
      }

      // OLED mode
      let oled = localStorage.getItem(OLED_KEY) === "1";
      function applyOled() {
        document.body.classList.toggle("oled", oled);
        els.oledBtn.classList.toggle("active", oled);
      }
      applyOled();
      els.oledBtn.addEventListener("click", () => {
        oled = !oled;
        localStorage.setItem(OLED_KEY, oled ? "1" : "0");
        applyOled();
      });

      function showToast(msg) {
        els.toast.textContent = msg;
        els.toast.classList.add("show");
        clearTimeout(toastTimer);
        toastTimer = setTimeout(() => els.toast.classList.remove("show"), 1800);
      }

      function fmtTime(sec) {
        const s = Math.max(0, Math.floor(sec || 0));
        const h = Math.floor(s / 3600);
        const m = Math.floor((s % 3600) / 60);
        const r = s % 60;
        if (h > 0) return `${h}:${String(m).padStart(2, "0")}:${String(r).padStart(2, "0")}`;
        return `${m}:${String(r).padStart(2, "0")}`;
      }

      function setSliderPct(el, value, max) {
        const pct = max > 0 ? Math.min(100, Math.max(0, (value / max) * 100)) : 0;
        el.style.setProperty("--pct", `${pct}%`);
      }

      function setStatus(kind, text) {
        els.statusDot.className = "dot" + (kind === "ok" ? " ok" : kind === "err" ? " err" : "");
        els.statusText.textContent = text;
      }

      function triggerKick(el, cls) {
        el.classList.remove(cls);
        void el.offsetWidth;
        el.classList.add(cls);
      }

      // --- Swipe-up Queue Drawer ---
      function openQueueDrawer() {
        if (!bridgeConnected) return;
        queueOpen = true;
        els.queueDrawer.classList.remove("dragging");
        els.queueBackdrop.classList.remove("dragging");
        els.queueDrawer.style.transform = "";
        els.queueBackdrop.style.opacity = "";
        els.queueBackdrop.style.pointerEvents = "";
        els.queueDrawer.classList.add("open");
        els.queueBackdrop.classList.add("open");
        els.queueDrawer.setAttribute("aria-hidden", "false");
      }

      function closeQueueDrawer() {
        queueOpen = false;
        els.queueDrawer.classList.remove("dragging", "open");
        els.queueBackdrop.classList.remove("dragging", "open");
        els.queueDrawer.style.transform = "";
        els.queueBackdrop.style.opacity = "";
        els.queueBackdrop.style.pointerEvents = "";
        els.queueDrawer.setAttribute("aria-hidden", "true");
      }

      function updateViewVisibility() {
        if (!bridgeConnected) {
          els.offlineView.classList.remove("hidden");
          els.nowView.classList.add("hidden");
          closeQueueDrawer();
          return;
        }
        els.offlineView.classList.add("hidden");
        els.nowView.classList.remove("hidden");
      }

      els.closeQueueBtn.addEventListener("click", closeQueueDrawer);
      els.queueBackdrop.addEventListener("click", closeQueueDrawer);

      // Drawer swipe gesture controller (supports touch + mouse drag on peek/header + swipe up on Now Playing)
      let drawerGesture = null;

      function isInteractiveControl(target) {
        return Boolean(
          target.closest("input, button, textarea, select, #randomBtn, .q-drag-handle")
        );
      }

      function beginDrawerGesture(mode, clientX, clientY, fromPeek) {
        if (!bridgeConnected) return;
        if (wheelOpen || !els.genreSheet.classList.contains("hidden") || !els.authModal.classList.contains("hidden")) {
          return;
        }
        drawerGesture = {
          mode, // "open" | "close"
          fromPeek: Boolean(fromPeek),
          startX: clientX,
          startY: clientY,
          lastY: clientY,
          lastT: performance.now(),
          velocity: 0,
          active: false,
          moved: false,
          drawerH: Math.max(320, els.queueDrawer.offsetHeight || window.innerHeight * 0.85),
        };
      }

      function moveDrawerGesture(clientX, clientY, ev) {
        if (!drawerGesture || isDraggingQueue) return;
        const dx = clientX - drawerGesture.startX;
        const dy = clientY - drawerGesture.startY;
        const absX = Math.abs(dx);
        const absY = Math.abs(dy);

        if (absX > 6 || absY > 6) {
          drawerGesture.moved = true;
        }

        if (!drawerGesture.active) {
          if (absY < 8) return;
          if (absX > absY * 0.9) {
            drawerGesture = null;
            return;
          }
          if (drawerGesture.mode === "open" && dy >= 0) {
            if (!drawerGesture.fromPeek) drawerGesture = null;
            return;
          }
          if (drawerGesture.mode === "close" && dy <= 0) {
            drawerGesture = null;
            return;
          }
          drawerGesture.active = true;
          els.queueDrawer.classList.add("dragging");
          els.queueBackdrop.classList.add("dragging");
          els.queueBackdrop.style.pointerEvents = "auto";
        }

        if (ev && ev.cancelable) ev.preventDefault();

        const now = performance.now();
        const dt = Math.max(1, now - drawerGesture.lastT);
        drawerGesture.velocity = (clientY - drawerGesture.lastY) / dt;
        drawerGesture.lastY = clientY;
        drawerGesture.lastT = now;

        const H = drawerGesture.drawerH;
        let offsetY = 0;
        let progress = 0;
        if (drawerGesture.mode === "open") {
          offsetY = Math.max(0, Math.min(H, H + dy));
          progress = 1 - offsetY / H;
        } else {
          offsetY = Math.max(0, Math.min(H, dy));
          progress = 1 - offsetY / H;
        }
        els.queueDrawer.style.transform = `translateX(-50%) translateY(${offsetY.toFixed(1)}px)`;
        els.queueBackdrop.style.opacity = String(Math.max(0, Math.min(1, progress)).toFixed(3));
      }

      function endDrawerGesture() {
        if (!drawerGesture) return;
        const g = drawerGesture;
        drawerGesture = null;

        if (!g.active) {
          if (g.fromPeek && !g.moved && !queueOpen) {
            openQueueDrawer();
          }
          return;
        }

        const dy = g.lastY - g.startY;
        const H = g.drawerH;
        if (g.mode === "open") {
          if (-dy > H * 0.2 || g.velocity < -0.35) {
            openQueueDrawer();
          } else {
            closeQueueDrawer();
          }
        } else {
          if (dy > H * 0.22 || g.velocity > 0.35) {
            closeQueueDrawer();
          } else {
            openQueueDrawer();
          }
        }
      }

      // Peek bar: drag up OR tap to open
      els.queuePeek.addEventListener("pointerdown", (e) => {
        if (e.pointerType === "mouse" && e.button !== 0) return;
        beginDrawerGesture("open", e.clientX, e.clientY, true);
      });

      els.queuePeek.addEventListener("keydown", (e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          openQueueDrawer();
        }
      });

      // Swipe up anywhere on non-interactive parts of Now Playing (album art, track area)
      els.nowView.addEventListener("touchstart", (e) => {
        if (queueOpen || e.touches.length !== 1) return;
        if (e.target.closest("#queuePeek")) return;
        if (isInteractiveControl(e.target)) return;
        const t = e.touches[0];
        beginDrawerGesture("open", t.clientX, t.clientY, false);
      }, { passive: true });

      // Swipe down on Queue Drawer header
      els.queueDrawerTop.addEventListener("pointerdown", (e) => {
        if (!queueOpen) return;
        if (e.pointerType === "mouse" && e.button !== 0) return;
        if (e.target.closest("button")) return;
        beginDrawerGesture("close", e.clientX, e.clientY, false);
      });

      // Swipe down on Queue List when scrolled to very top
      els.queueList.addEventListener("touchstart", (e) => {
        if (!queueOpen || isDraggingQueue || e.touches.length !== 1) return;
        if (e.target.closest(".q-drag-handle")) return;
        if (els.queueList.scrollTop > 2) return;
        const t = e.touches[0];
        beginDrawerGesture("close", t.clientX, t.clientY, false);
      }, { passive: true });

      window.addEventListener("touchmove", (e) => {
        if (!drawerGesture || e.touches.length !== 1) return;
        const t = e.touches[0];
        moveDrawerGesture(t.clientX, t.clientY, e);
      }, { passive: false });

      window.addEventListener("pointermove", (e) => {
        if (!drawerGesture || e.pointerType === "touch") return;
        moveDrawerGesture(e.clientX, e.clientY, e);
      });

      window.addEventListener("touchend", () => endDrawerGesture());
      window.addEventListener("touchcancel", () => {
        if (!drawerGesture) return;
        const wasOpen = queueOpen;
        drawerGesture = null;
        if (wasOpen) openQueueDrawer();
        else closeQueueDrawer();
      });
      window.addEventListener("pointerup", (e) => {
        if (e.pointerType === "touch") return;
        endDrawerGesture();
      });

      document.addEventListener("keydown", (e) => {
        if (e.key === "Escape") {
          if (wheelOpen) closeWheel(false);
          else if (!els.genreSheet.classList.contains("hidden")) els.genreSheet.classList.add("hidden");
          else if (queueOpen) closeQueueDrawer();
        }
      });

      function sendCmd(payload) {
        const msg = JSON.stringify(payload);
        if (ws && ws.readyState === WebSocket.OPEN) {
          ws.send(msg);
          return true;
        }
        showToast("Sin conexión con el PC");
        return false;
      }

      // --- Queue Rendering + Pointer Drag-and-Drop Reordering ---
      function updateQueuePeekSummary(list) {
        const count = list.length;
        els.queuePeekCount.textContent = String(count);
        if (count > 0) {
          const first = list[0];
          const label = first.artist ? `${first.title || "Sin título"} · ${first.artist}` : (first.title || "Sin título");
          els.queuePeekNext.textContent = label;
        } else {
          els.queuePeekNext.textContent = "Desliza para abrir la cola";
        }
      }

      function setupQueueItemDrag(handle, row, fromPos) {
        handle.addEventListener("pointerdown", (e) => {
          if (e.pointerType === "mouse" && e.button !== 0) return;
          if (renderedQueue.length < 2) return;
          e.preventDefault();
          e.stopPropagation();

          const rows = Array.from(els.queueList.querySelectorAll(".q-item"));
          if (rows.length < 2 || !rows[fromPos]) return;

          isDraggingQueue = true;
          vibrate(10);

          try { handle.setPointerCapture(e.pointerId); } catch {}

          const rects = rows.map((r) => r.getBoundingClientRect());
          const rowPitch = rects.length > 1 ? (rects[1].top - rects[0].top) : (rects[0].height + 8);
          const startClientY = e.clientY;
          const startScrollTop = els.queueList.scrollTop;
          let lastClientY = e.clientY;
          let currentPos = fromPos;
          let autoScrollRaf = null;

          row.classList.add("is-dragging");
          els.queueList.classList.add("is-reordering");

          function updateLayout() {
            const scrollDelta = els.queueList.scrollTop - startScrollTop;
            const deltaY = (lastClientY - startClientY) + scrollDelta;
            const minDy = -fromPos * rowPitch - 10;
            const maxDy = (rows.length - 1 - fromPos) * rowPitch + 10;
            const clampedDy = Math.max(minDy, Math.min(maxDy, deltaY));

            row.style.transform = `translate3d(0, ${clampedDy.toFixed(1)}px, 0) scale(1.02)`;

            const nextPos = Math.max(
              0,
              Math.min(rows.length - 1, fromPos + Math.round(deltaY / rowPitch))
            );

            if (nextPos !== currentPos) {
              currentPos = nextPos;
              vibrate(8);
              rows.forEach((other, i) => {
                if (i === fromPos) return;
                if (fromPos < currentPos && i > fromPos && i <= currentPos) {
                  other.style.transform = `translate3d(0, ${(-rowPitch).toFixed(1)}px, 0)`;
                } else if (fromPos > currentPos && i >= currentPos && i < fromPos) {
                  other.style.transform = `translate3d(0, ${rowPitch.toFixed(1)}px, 0)`;
                } else {
                  other.style.transform = "";
                }
              });
            }
          }

          function autoScrollStep() {
            if (!isDraggingQueue) return;
            const listRect = els.queueList.getBoundingClientRect();
            const edge = 48;
            let speed = 0;
            if (lastClientY < listRect.top + edge) {
              speed = -Math.ceil(((listRect.top + edge - lastClientY) / edge) * 9);
            } else if (lastClientY > listRect.bottom - edge) {
              speed = Math.ceil(((lastClientY - (listRect.bottom - edge)) / edge) * 9);
            }
            if (speed !== 0) {
              els.queueList.scrollTop += speed;
              updateLayout();
            }
            autoScrollRaf = requestAnimationFrame(autoScrollStep);
          }
          autoScrollRaf = requestAnimationFrame(autoScrollStep);

          function onMove(ev) {
            if (ev.pointerId !== e.pointerId) return;
            if (ev.cancelable) ev.preventDefault();
            lastClientY = ev.clientY;
            updateLayout();
          }

          function finishDrag(commit) {
            if (autoScrollRaf) cancelAnimationFrame(autoScrollRaf);
            handle.removeEventListener("pointermove", onMove);
            handle.removeEventListener("pointerup", onUp);
            handle.removeEventListener("pointercancel", onCancel);
            try { handle.releasePointerCapture(e.pointerId); } catch {}

            rows.forEach((r) => {
              r.classList.remove("is-dragging");
              r.style.transform = "";
            });
            els.queueList.classList.remove("is-reordering");
            isDraggingQueue = false;

            if (commit && currentPos !== fromPos) {
              const movedItem = renderedQueue[fromPos];
              const destItem = renderedQueue[currentPos];
              if (movedItem && destItem) {
                const targetIndex = destItem.index;
                // Optimistically reorder local copy for instant visual stability
                const optimistic = renderedQueue.slice();
                const [spliced] = optimistic.splice(fromPos, 1);
                optimistic.splice(currentPos, 0, spliced);
                const reindexed = optimistic.map((it, idx) =>
                  Object.assign({}, it, { index: renderedQueue[idx].index })
                );
                pendingQueueItems = null;
                lastQueueKey = "";
                renderQueue(reindexed);
                sendCmd({ cmd: "move", value: movedItem.index, to: targetIndex, id: movedItem.id });
              }
              return;
            }

            if (pendingQueueItems) {
              const queued = pendingQueueItems;
              pendingQueueItems = null;
              renderQueue(queued);
            }
          }

          function onUp(ev) {
            if (ev.pointerId !== e.pointerId) return;
            finishDrag(true);
          }

          function onCancel(ev) {
            if (ev.pointerId !== e.pointerId) return;
            finishDrag(false);
          }

          handle.addEventListener("pointermove", onMove, { passive: false });
          handle.addEventListener("pointerup", onUp);
          handle.addEventListener("pointercancel", onCancel);
        });
      }

      function renderQueue(items) {
        const list = Array.isArray(items) ? items : [];
        updateQueuePeekSummary(list);
        els.queueCount.textContent = list.length === 1 ? "1 canción" : `${list.length} canciones`;

        if (isDraggingQueue) {
          pendingQueueItems = list;
          return;
        }

        const key = list.map((it) => `${it.index}:${it.id}:${it.title}`).join("|");
        if (key === lastQueueKey) return;
        lastQueueKey = key;
        renderedQueue = list.slice();

        els.queueList.textContent = "";
        if (list.length === 0) {
          const empty = document.createElement("div");
          empty.className = "empty-card";
          empty.textContent = "No hay próximas canciones en la cola.";
          els.queueList.appendChild(empty);
          return;
        }

        list.forEach((item, pos) => {
          const row = document.createElement("div");
          row.className = "q-item";

          const main = document.createElement("div");
          main.className = "q-main";
          main.addEventListener("click", () => {
            sendCmd({ cmd: "jump", value: item.index, id: item.id });
            closeQueueDrawer();
          });

          const art = document.createElement("img");
          art.className = "q-art";
          art.alt = "";
          art.loading = "lazy";
          if (item.cover_url) {
            art.src = item.cover_url;
          }
          main.appendChild(art);

          const info = document.createElement("div");
          info.className = "q-info";

          const title = document.createElement("div");
          title.className = "q-title";
          title.textContent = item.title || "Sin título";
          info.appendChild(title);

          const sub = document.createElement("div");
          sub.className = "q-sub";
          const dur = item.duration ? ` · ${fmtTime(item.duration)}` : "";
          sub.textContent = `${item.artist || "Artista desconocido"}${dur}`;
          info.appendChild(sub);

          main.appendChild(info);
          row.appendChild(main);

          const actions = document.createElement("div");
          actions.className = "q-actions";

          const rmBtn = document.createElement("button");
          rmBtn.className = "q-btn danger";
          rmBtn.type = "button";
          rmBtn.title = "Quitar";
          rmBtn.setAttribute("aria-label", "Quitar de la cola");
          rmBtn.textContent = "✕";
          rmBtn.addEventListener("click", (e) => {
            e.stopPropagation();
            sendCmd({ cmd: "remove", value: item.index, id: item.id });
          });
          actions.appendChild(rmBtn);

          const handle = document.createElement("button");
          handle.className = "q-drag-handle";
          handle.type = "button";
          handle.title = "Arrastra para reordenar";
          handle.setAttribute("aria-label", "Arrastra para reordenar");
          handle.innerHTML = `<svg viewBox="0 0 24 24"><line x1="5" y1="8" x2="19" y2="8"/><line x1="5" y1="12" x2="19" y2="12"/><line x1="5" y1="16" x2="19" y2="16"/></svg>`;
          setupQueueItemDrag(handle, row, pos);
          actions.appendChild(handle);

          row.appendChild(actions);
          els.queueList.appendChild(row);
        });
      }

      function renderProgress() {
        const dur = state ? Math.max(0, state.duration || 0) : 0;
        const clamped = dur > 0 ? Math.min(localPos, dur) : 0;
        if (!isSeeking) {
          els.seekRange.max = String(Math.max(1, dur));
          els.seekRange.value = String(Math.floor(clamped));
          setSliderPct(els.seekRange, clamped, dur);
          els.timePos.textContent = fmtTime(clamped);
        }
        els.timeDur.textContent = fmtTime(dur);
      }

      function syncPlayIcons(playing) {
        document.body.classList.toggle("paused", !playing);
        els.playIcon.classList.toggle("hidden", playing);
        els.pauseIcon.classList.toggle("hidden", !playing);
        els.miniPlayIcon.classList.toggle("hidden", playing);
        els.miniPauseIcon.classList.toggle("hidden", !playing);
      }

      function renderState(event) {
        bridgeConnected = Boolean(event && event.connected);
        state = event && event.state ? event.state : null;

        if (!bridgeConnected) {
          els.offlineTitle.textContent = "Esperando a Aeri…";
          els.offlineDesc.textContent = "El puente en tu PC está activo, pero no logra conectarse a ytm-rs / Aeri.";
          els.aeriSteps.classList.remove("hidden");
          setStatus("warn", "Esperando a Aeri");
          updateViewVisibility();
          return;
        }

        setStatus("ok", "Conectado a Aeri");
        updateViewVisibility();

        if (!state) return;

        const nextTrackId = state.id || "";
        if (nextTrackId !== currentTrackId) {
          currentTrackId = nextTrackId;
          lastPrevTapAt = 0;
        }

        const hasTrack = Boolean(state.id || state.title);
        const titleText = hasTrack ? (state.title || "Sin título") : "Nada reproduciéndose";
        const artistText = hasTrack ? (state.artist || "") : "Pon una canción en Aeri";

        els.trackTitle.textContent = titleText;
        els.trackArtist.textContent = artistText;
        els.trackAlbum.textContent = state.album || "";

        els.miniTrackTitle.textContent = titleText;
        els.miniTrackArtist.textContent = artistText || "Aeri Remote";

        const cover = state.cover_url || "";
        if (cover !== currentCoverUrl) {
          currentCoverUrl = cover;
          if (cover) {
            els.coverImg.src = cover;
            els.coverImg.classList.remove("hidden");
            els.coverPlaceholder.classList.add("hidden");
            els.miniCoverImg.src = cover;
            els.miniCoverImg.classList.remove("hidden");
            els.ambient.style.backgroundImage = `url("${cover}")`;
          } else {
            els.coverImg.removeAttribute("src");
            els.coverImg.classList.add("hidden");
            els.coverPlaceholder.classList.remove("hidden");
            els.miniCoverImg.removeAttribute("src");
            els.miniCoverImg.classList.add("hidden");
            els.ambient.style.backgroundImage = "none";
          }
        }

        syncPlayIcons(Boolean(state.playing));

        els.likeBtn.classList.toggle("active", Boolean(state.liked));
        els.likeBtn.classList.toggle("filled", Boolean(state.liked));
        els.dislikeBtn.classList.toggle("active-dislike", Boolean(state.disliked));
        els.dislikeBtn.classList.toggle("filled", Boolean(state.disliked));

        els.shuffleBtn.classList.toggle("active", Boolean(state.shuffle));
        els.shuffleBtn.classList.toggle("dim", !state.shuffle);

        const rep = state.repeat || "off";
        els.repeatBtn.classList.toggle("active", rep !== "off");
        els.repeatBtn.classList.toggle("dim", rep === "off");
        els.repeatOneBadge.classList.toggle("hidden", rep !== "one");

        if (!isSeeking) {
          localPos = state.position || 0;
          lastTickAt = Date.now();
        }
        renderProgress();

        const vol = Math.min(1, Math.max(0, Number.isFinite(state.volume) ? state.volume : 1));
        if (vol > 0.01) lastNonZeroVol = vol;
        if (!isVolDragging) {
          const pct = Math.round(vol * 100);
          els.volRange.value = String(pct);
          els.volPct.textContent = `${pct}%`;
          setSliderPct(els.volRange, pct, 100);
        }
        els.volIcon.classList.toggle("hidden", vol <= 0.001);
        els.muteIcon.classList.toggle("hidden", vol > 0.001);

        renderQueue(state.up_next);
      }

      // Smooth 1s progress interpolation while playing
      setInterval(() => {
        if (!bridgeConnected || !state || !state.playing || isSeeking) return;
        const now = Date.now();
        const dt = (now - lastTickAt) / 1000;
        lastTickAt = now;
        localPos = Math.min(state.duration || 0, localPos + dt);
        renderProgress();
      }, 500);

      // Transport controls
      function togglePlay() {
        if (state) {
          state.playing = !state.playing;
          syncPlayIcons(state.playing);
          lastTickAt = Date.now();
        }
        sendCmd({ cmd: "toggle" });
      }

      els.playBtn.addEventListener("click", togglePlay);
      els.miniPlayBtn.addEventListener("click", togglePlay);

      els.nextBtn.addEventListener("click", () => sendCmd({ cmd: "next" }));

      // Smart Prev button: 1st tap restarts the song to 0:00, 2nd tap (or already near 0:00) plays previous track
      els.prevBtn.addEventListener("click", () => {
        const now = Date.now();
        triggerKick(els.prevBtn, "kick-prev");
        const isDoubleTap = now - lastPrevTapAt < 2500;
        if (!isDoubleTap && localPos > 3) {
          localPos = 0;
          lastTickAt = now;
          lastPrevTapAt = now;
          renderProgress();
          sendCmd({ cmd: "restart" });
          showToast("↺ Inicio");
        } else {
          lastPrevTapAt = 0;
          sendCmd({ cmd: "prev" });
        }
      });

      els.shuffleBtn.addEventListener("click", () => sendCmd({ cmd: "shuffle" }));
      els.repeatBtn.addEventListener("click", () => sendCmd({ cmd: "repeat" }));
      els.likeBtn.addEventListener("click", () => sendCmd({ cmd: "like" }));
      els.dislikeBtn.addEventListener("click", () => sendCmd({ cmd: "dislike" }));

      els.back10Btn.addEventListener("click", () => {
        triggerKick(els.back10Btn, "kick-ccw");
        const target = Math.max(0, localPos - 10);
        localPos = target;
        lastTickAt = Date.now();
        renderProgress();
        sendCmd({ cmd: "seek", value: Math.floor(target) });
      });

      els.fwd10Btn.addEventListener("click", () => {
        triggerKick(els.fwd10Btn, "kick-cw");
        const dur = state ? (state.duration || 0) : 0;
        const target = dur > 0 ? Math.min(dur, localPos + 10) : localPos + 10;
        localPos = target;
        lastTickAt = Date.now();
        renderProgress();
        sendCmd({ cmd: "seek", value: Math.floor(target) });
      });

      // Seek slider
      els.seekRange.addEventListener("input", () => {
        isSeeking = true;
        const v = Number(els.seekRange.value);
        const dur = state ? (state.duration || 0) : 0;
        els.timePos.textContent = fmtTime(v);
        setSliderPct(els.seekRange, v, dur);
      });

      function commitSeek() {
        if (!isSeeking) return;
        const v = Number(els.seekRange.value);
        isSeeking = false;
        localPos = v;
        lastTickAt = Date.now();
        renderProgress();
        sendCmd({ cmd: "seek", value: v });
      }
      els.seekRange.addEventListener("change", commitSeek);
      els.seekRange.addEventListener("pointerup", commitSeek);
      els.seekRange.addEventListener("touchend", commitSeek);

      // Volume slider
      function sendVolThrottled(val) {
        if (volThrottleTimer) return;
        sendCmd({ cmd: "set_volume", value: val });
        volThrottleTimer = setTimeout(() => { volThrottleTimer = null; }, 80);
      }

      els.volRange.addEventListener("input", () => {
        isVolDragging = true;
        const pct = Number(els.volRange.value);
        els.volPct.textContent = `${pct}%`;
        setSliderPct(els.volRange, pct, 100);
        sendVolThrottled(pct / 100);
      });

      function commitVol() {
        if (!isVolDragging) return;
        isVolDragging = false;
        const pct = Number(els.volRange.value);
        sendCmd({ cmd: "set_volume", value: pct / 100 });
      }
      els.volRange.addEventListener("change", commitVol);
      els.volRange.addEventListener("pointerup", commitVol);
      els.volRange.addEventListener("touchend", commitVol);

      els.volDownBtn.addEventListener("click", () => sendCmd({ cmd: "volume_down" }));
      els.volUpBtn.addEventListener("click", () => sendCmd({ cmd: "volume_up" }));
      els.muteBtn.addEventListener("click", () => {
        const cur = state ? (state.volume || 0) : 1;
        if (cur > 0.001) {
          lastNonZeroVol = cur;
          sendCmd({ cmd: "set_volume", value: 0 });
        } else {
          sendCmd({ cmd: "set_volume", value: lastNonZeroVol || 0.7 });
        }
      });

      // Enqueue
      function handleEnqueue(next) {
        const raw = els.enqueueInput.value.trim();
        if (!raw) {
          showToast("Pega un enlace o ID");
          return;
        }
        if (sendCmd({ cmd: "enqueue", value: raw, next })) {
          els.enqueueInput.value = "";
          showToast(next ? "Enviada como siguiente" : "Enviada al final");
        }
      }
      els.enqueueNextBtn.addEventListener("click", () => handleEnqueue(true));
      els.enqueueEndBtn.addEventListener("click", () => handleEnqueue(false));
      els.enqueueInput.addEventListener("keydown", (e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          handleEnqueue(true);
        }
      });

      // Auth modal
      function showAuthModal(errMsg) {
        els.authErr.textContent = errMsg || "";
        els.authModal.classList.remove("hidden");
        els.tokenInput.value = token;
      }

      els.authForm.addEventListener("submit", async (e) => {
        e.preventDefault();
        const candidate = els.tokenInput.value.trim();
        if (!candidate) return;
        token = candidate;
        localStorage.setItem(TOKEN_KEY, token);
        els.authErr.textContent = "";
        const ok = await checkAuth();
        if (ok) {
          syncManifestToken(token);
          els.authModal.classList.add("hidden");
          connectWs(true);
        } else {
          els.authErr.textContent = "Token incorrecto. Revisa la consola de tu PC.";
        }
      });

      async function checkAuth() {
        try {
          const qs = token ? `?token=${encodeURIComponent(token)}` : "";
          const res = await fetch(`/api/state${qs}`, { cache: "no-store" });
          if (res.status === 401) {
            return false;
          }
          if (res.status === 429) {
            showBridgeOffline();
            els.offlineTitle.textContent = "Demasiados intentos";
            els.offlineDesc.textContent = "Espera un minuto antes de volver a intentarlo.";
            return null;
          }
          if (res.ok) {
            const data = await res.json();
            renderState(data);
          }
          return true;
        } catch {
          return true; // Network hiccup; let WS retry
        }
      }

      function scheduleReconnect() {
        clearTimeout(reconnectTimer);
        reconnectTimer = setTimeout(() => connectWs(false), backoffMs);
        backoffMs = Math.min(3000, backoffMs * 1.7);
      }

      function showBridgeOffline() {
        bridgeConnected = false;
        state = null;
        els.offlineTitle.textContent = "Servidor desconectado";
        els.offlineDesc.textContent = "Comprueba que Aeri Remote esté abierto en tu PC y que ambos dispositivos estén en la misma red.";
        els.aeriSteps.classList.add("hidden");
        setStatus("err", "Reconectando…");
        updateViewVisibility();
      }

      async function connectWs(force) {
        if (ws && (ws.readyState === WebSocket.OPEN || ws.readyState === WebSocket.CONNECTING)) {
          if (!force) return;
          try { ws.close(); } catch {}
        }

        const authed = await checkAuth();
        if (authed === null) {
          scheduleReconnect();
          return;
        }
        if (!authed) {
          setStatus("err", "Token requerido");
          showAuthModal("");
          return;
        }

        const proto = window.location.protocol === "https:" ? "wss:" : "ws:";
        const qs = token ? `?token=${encodeURIComponent(token)}` : "";
        const url = `${proto}//${window.location.host}/ws${qs}`;

        try {
          ws = new WebSocket(url);
        } catch {
          showBridgeOffline();
          scheduleReconnect();
          return;
        }

        const socket = ws;
        socket.addEventListener("open", () => {
          if (ws !== socket) return;
          clearTimeout(reconnectTimer);
          backoffMs = 500;
          els.authModal.classList.add("hidden");
        });

        socket.addEventListener("message", (ev) => {
          if (ws !== socket) return;
          try {
            const data = JSON.parse(ev.data);
            renderState(data);
          } catch {}
        });

        socket.addEventListener("close", () => {
          if (ws !== socket) return;
          showBridgeOffline();
          scheduleReconnect();
        });

        socket.addEventListener("error", () => {
          try { socket.close(); } catch {}
        });
      }

      els.retryBtn.addEventListener("click", () => {
        backoffMs = 500;
        connectWs(true);
      });

      document.addEventListener("visibilitychange", () => {
        if (document.visibilityState === "visible") {
          backoffMs = 500;
          connectWs(false);
        }
      });

      // --- Randomizer & Translucent Frosted Glass Radial Genre Wheel ---
      const GENRE_COLORS = ["#38bdf8", "#fb7185", "#f59e0b", "#34d399", "#fb923c", "#2dd4bf", "#a78bfa", "#f43f5e"];
      let genreData = { genres: [], history_available: false, history_count: 0, last_genre_id: null };
      let selectedColor = GENRE_COLORS[0];
      let expandedGenreId = null;
      let wheelOpen = false;
      let wheelSlices = [];
      let wheelHoverIdx = -1;
      let pressTimer = null;
      let pointerActive = false;
      let burstTimer = null;

      function hexToRgb(hex) {
        const clean = String(hex || "#ff375f").replace("#", "").trim();
        let r = 255, g = 55, b = 95;
        if (clean.length === 3) {
          r = parseInt(clean[0] + clean[0], 16);
          g = parseInt(clean[1] + clean[1], 16);
          b = parseInt(clean[2] + clean[2], 16);
        } else if (clean.length === 6) {
          r = parseInt(clean.slice(0, 2), 16);
          g = parseInt(clean.slice(2, 4), 16);
          b = parseInt(clean.slice(4, 6), 16);
        }
        if (Number.isNaN(r) || Number.isNaN(g) || Number.isNaN(b)) {
          return [255, 92, 118];
        }
        return [r, g, b];
      }

      // Soften overly raw/neon RGB colors into refined translucent glass tones
      function refineColorRgb(hex) {
        const [r, g, b] = hexToRgb(hex);
        const avg = (r + g + b) / 3;
        // Gently temper harsh saturation (~22% toward balanced luminous pearl)
        const mix = (ch) => Math.round(ch * 0.78 + (avg * 0.55 + 95) * 0.22);
        return [
          Math.min(255, Math.max(40, mix(r))),
          Math.min(255, Math.max(40, mix(g))),
          Math.min(255, Math.max(40, mix(b))),
        ];
      }

      function rgbaStr(rgb, alpha) {
        return `rgba(${rgb[0]}, ${rgb[1]}, ${rgb[2]}, ${alpha})`;
      }

      function authQuery() {
        return token ? `?token=${encodeURIComponent(token)}` : "";
      }

      async function apiFetch(path, opts = {}) {
        const headers = Object.assign({}, opts.headers || {});
        if (opts.body && !headers["Content-Type"]) {
          headers["Content-Type"] = "application/json";
        }
        return fetch(`${path}${authQuery()}`, Object.assign({}, opts, { headers, cache: "no-store" }));
      }

      function syncRandomHeroLabel() {
        const lastId = genreData && genreData.last_genre_id;
        if (!lastId) {
          els.randomSub.textContent = "Mantén para rueda";
          return;
        }
        if (lastId === "historial") {
          els.randomSub.textContent = "Historial · mantén";
          return;
        }
        const found = (genreData.genres || []).find((g) => g.id === lastId);
        if (found) {
          els.randomSub.textContent = `${found.name} · mantén`;
          const rgb = refineColorRgb(found.color);
          els.vinylLabelStop1.setAttribute("stop-color", rgbaStr(rgb, 0.95));
          els.vinylLabelStop2.setAttribute("stop-color", rgbaStr(rgb, 0.65));
        }
      }

      async function fetchGenres() {
        try {
          const res = await apiFetch("/api/genres");
          if (res.ok) {
            genreData = await res.json();
            syncRandomHeroLabel();
            if (!els.genreSheet.classList.contains("hidden")) {
              renderGenreSheet();
            }
          }
        } catch {}
      }

      function triggerHeroBurst() {
        els.randomBtn.classList.add("burst");
        clearTimeout(burstTimer);
        burstTimer = setTimeout(() => els.randomBtn.classList.remove("burst"), 780);
      }

      async function triggerRandomize(genreId) {
        triggerHeroBurst();
        try {
          const body = genreId ? JSON.stringify({ genre_id: genreId }) : "{}";
          const res = await apiFetch("/api/randomize", { method: "POST", body });
          const data = await res.json().catch(() => ({}));
          if (!res.ok) {
            showToast(data.error || "No se pudo cambiar de género");
            return;
          }
          genreData.last_genre_id = data.genre_id;
          syncRandomHeroLabel();
          if (data.color) {
            const rgb = refineColorRgb(data.color);
            els.vinylLabelStop1.setAttribute("stop-color", rgbaStr(rgb, 0.95));
            els.vinylLabelStop2.setAttribute("stop-color", rgbaStr(rgb, 0.62));
          }
          const title = data.track && data.track.title ? data.track.title : "canción";
          if (data.repeat_all_warning) {
            showToast(`📻 ${data.genre_name} · desactiva Repetir Todo para nueva radio`);
          } else {
            showToast(`📻 ${data.genre_name} · ${title}`);
          }
        } catch {
          showToast("Sin conexión con el PC");
        }
      }

      function buildWheelSlices() {
        const list = (genreData.genres || []).map((g) => ({
          id: g.id,
          name: g.name,
          color: g.color || "#fb7185",
          rgb: refineColorRgb(g.color || "#fb7185"),
          count: g.count || 0,
        }));
        list.push({
          id: "historial",
          name: "Historial",
          color: "#38bdf8",
          rgb: refineColorRgb("#38bdf8"),
          count: genreData.history_count || 0,
        });
        return list;
      }

      function polar(cx, cy, r, angleRad) {
        return [cx + r * Math.cos(angleRad), cy + r * Math.sin(angleRad)];
      }

      function arcSlicePath(cx, cy, rInner, rOuter, a0, a1) {
        const [x0, y0] = polar(cx, cy, rOuter, a0);
        const [x1, y1] = polar(cx, cy, rOuter, a1);
        const [x2, y2] = polar(cx, cy, rInner, a1);
        const [x3, y3] = polar(cx, cy, rInner, a0);
        const large = a1 - a0 > Math.PI ? 1 : 0;
        return [
          `M ${x0.toFixed(2)} ${y0.toFixed(2)}`,
          `A ${rOuter} ${rOuter} 0 ${large} 1 ${x1.toFixed(2)} ${y1.toFixed(2)}`,
          `L ${x2.toFixed(2)} ${y2.toFixed(2)}`,
          `A ${rInner} ${rInner} 0 ${large} 0 ${x3.toFixed(2)} ${y3.toFixed(2)}`,
          "Z",
        ].join(" ");
      }

      function outerArcPath(cx, cy, r, a0, a1) {
        const [x0, y0] = polar(cx, cy, r, a0);
        const [x1, y1] = polar(cx, cy, r, a1);
        const large = a1 - a0 > Math.PI ? 1 : 0;
        return `M ${x0.toFixed(2)} ${y0.toFixed(2)} A ${r} ${r} 0 ${large} 1 ${x1.toFixed(2)} ${y1.toFixed(2)}`;
      }

      function createRadialGrad(ns, id, rgb, stops) {
        const grad = document.createElementNS(ns, "radialGradient");
        grad.setAttribute("id", id);
        grad.setAttribute("gradientUnits", "userSpaceOnUse");
        grad.setAttribute("cx", "160");
        grad.setAttribute("cy", "160");
        grad.setAttribute("r", "150");
        stops.forEach(([offset, alpha]) => {
          const st = document.createElementNS(ns, "stop");
          st.setAttribute("offset", offset);
          st.setAttribute("stop-color", `rgb(${rgb[0]}, ${rgb[1]}, ${rgb[2]})`);
          st.setAttribute("stop-opacity", String(alpha));
          grad.appendChild(st);
        });
        return grad;
      }

      function renderWheel() {
        wheelSlices = buildWheelSlices();
        const svg = els.wheelSvg;
        const ns = "http://www.w3.org/2000/svg";
        svg.textContent = "";

        const defs = document.createElementNS(ns, "defs");
        wheelSlices.forEach((slice, idx) => {
          defs.appendChild(
            createRadialGrad(ns, `wg-idle-${idx}`, slice.rgb, [
              ["38%", 0.12],
              ["74%", 0.24],
              ["100%", 0.38],
            ])
          );
          defs.appendChild(
            createRadialGrad(ns, `wg-active-${idx}`, slice.rgb, [
              ["38%", 0.26],
              ["74%", 0.52],
              ["100%", 0.72],
            ])
          );
        });
        svg.appendChild(defs);

        // Subtle decorative vinyl groove circles
        [86, 122].forEach((r) => {
          const ring = document.createElementNS(ns, "circle");
          ring.setAttribute("cx", "160");
          ring.setAttribute("cy", "160");
          ring.setAttribute("r", String(r));
          ring.setAttribute("fill", "none");
          ring.setAttribute("stroke", "rgba(255,255,255,0.045)");
          ring.setAttribute("stroke-width", "0.9");
          svg.appendChild(ring);
        });

        const n = wheelSlices.length;
        const step = (Math.PI * 2) / n;
        const startOffset = -Math.PI / 2 - step / 2;
        const pad = Math.min(0.028, step * 0.045);

        wheelSlices.forEach((slice, idx) => {
          const a0 = startOffset + idx * step;
          const a1 = a0 + step;
          const mid = (a0 + a1) / 2;
          const slicePathD = arcSlicePath(160, 160, 64, 148, a0 + pad, a1 - pad);

          const g = document.createElementNS(ns, "g");
          g.setAttribute("class", "wheel-slice" + (slice.count === 0 ? " empty" : ""));
          g.dataset.idx = String(idx);

          // 1. Frosted dark translucent base petal
          const base = document.createElementNS(ns, "path");
          base.setAttribute("class", "wheel-glass-base");
          base.setAttribute("d", slicePathD);
          g.appendChild(base);

          // 2. Soft translucent radial glass tint
          const tint = document.createElementNS(ns, "path");
          tint.setAttribute("class", "wheel-tint-fill");
          tint.setAttribute("d", slicePathD);
          tint.setAttribute("fill", `url(#wg-idle-${idx})`);
          g.appendChild(tint);

          // 3. Refined glowing outer rim arc
          const rim = document.createElementNS(ns, "path");
          rim.setAttribute("class", "wheel-rim");
          rim.setAttribute("d", outerArcPath(160, 160, 147.5, a0 + pad + 0.015, a1 - pad - 0.015));
          rim.setAttribute("stroke", `rgb(${slice.rgb[0]}, ${slice.rgb[1]}, ${slice.rgb[2]})`);
          rim.setAttribute("stroke-opacity", "0.62");
          rim.setAttribute("stroke-width", "2.4");
          g.appendChild(rim);

          const [lx, ly] = polar(160, 160, 108, mid);
          const label = document.createElementNS(ns, "text");
          label.setAttribute("class", "wheel-label");
          label.setAttribute("x", lx.toFixed(1));
          label.setAttribute("y", (ly - 6).toFixed(1));
          label.textContent = slice.name.length > 13 ? `${slice.name.slice(0, 12)}…` : slice.name;
          g.appendChild(label);

          const cnt = document.createElementNS(ns, "text");
          cnt.setAttribute("class", "wheel-count");
          cnt.setAttribute("x", lx.toFixed(1));
          cnt.setAttribute("y", (ly + 10).toFixed(1));
          cnt.textContent = slice.count === 1 ? "1 tema" : `${slice.count}`;
          g.appendChild(cnt);

          svg.appendChild(g);
        });

        setWheelHover(-1);
      }

      function setWheelHover(idx) {
        const changed = idx !== wheelHoverIdx;
        wheelHoverIdx = idx;
        if (changed && idx >= 0) vibrate(7);

        const nodes = els.wheelSvg.querySelectorAll(".wheel-slice");
        nodes.forEach((node, i) => {
          const active = i === idx;
          node.classList.toggle("active", active);
          const slice = wheelSlices[i];
          const tint = node.querySelector(".wheel-tint-fill");
          const rim = node.querySelector(".wheel-rim");
          if (tint) {
            tint.setAttribute("fill", active ? `url(#wg-active-${i})` : `url(#wg-idle-${i})`);
          }
          if (rim) {
            rim.setAttribute("stroke-opacity", active ? "1" : "0.58");
            rim.setAttribute("stroke-width", active ? "3.6" : "2.4");
          }
          if (slice) {
            node.style.filter = active
              ? `drop-shadow(0 0 14px ${rgbaStr(slice.rgb, 0.42)})`
              : "";
          }
        });

        if (idx >= 0 && wheelSlices[idx]) {
          const s = wheelSlices[idx];
          els.wheelHub.style.borderColor = rgbaStr(s.rgb, 0.72);
          els.wheelHub.style.setProperty("--hub-glow", rgbaStr(s.rgb, 0.34));
          els.wheelHubTitle.textContent = s.name;
          if (s.id === "historial") {
            els.wheelHubSub.textContent = s.count > 0 ? `${s.count} en history.db` : "Sin history.db";
          } else {
            els.wheelHubSub.textContent = s.count === 0 ? "Vacío — usa la etiqueta" : s.count === 1 ? "1 canción" : `${s.count} canciones`;
          }
        } else {
          els.wheelHub.style.borderColor = "rgba(255,255,255,0.16)";
          els.wheelHub.style.setProperty("--hub-glow", "rgba(255,255,255,0.08)");
          els.wheelHubTitle.textContent = "Cancelar";
          els.wheelHubSub.textContent = "Desliza a un género";
        }
      }

      function updateWheelFromPoint(clientX, clientY) {
        if (!wheelOpen || wheelSlices.length === 0) return;
        const rect = els.wheelStage.getBoundingClientRect();
        const cx = rect.left + rect.width / 2;
        const cy = rect.top + rect.height / 2;
        const dx = clientX - cx;
        const dy = clientY - cy;
        const dist = Math.hypot(dx, dy);
        if (dist < rect.width * 0.17) {
          setWheelHover(-1);
          return;
        }
        const n = wheelSlices.length;
        const step = (Math.PI * 2) / n;
        const startOffset = -Math.PI / 2 - step / 2;
        let angle = Math.atan2(dy, dx) - startOffset;
        angle = ((angle % (Math.PI * 2)) + Math.PI * 2) % (Math.PI * 2);
        const idx = Math.floor(angle / step) % n;
        if (idx !== wheelHoverIdx) {
          setWheelHover(idx);
        }
      }

      function openWheel() {
        wheelOpen = true;
        vibrate(14);
        els.randomBtn.classList.remove("holding");
        renderWheel();
        els.wheelOverlay.classList.remove("hidden");
      }

      function closeWheel(commit) {
        if (!wheelOpen) return;
        const picked = commit && wheelHoverIdx >= 0 ? wheelSlices[wheelHoverIdx] : null;
        wheelOpen = false;
        els.wheelOverlay.classList.add("hidden");
        if (picked) {
          if (picked.count === 0) {
            showToast(picked.id === "historial" ? "history.db no encontrado" : `${picked.name} está vacío — usa la etiqueta`);
          } else {
            triggerRandomize(picked.id);
          }
        }
      }

      // Pointer + touch handling for short-tap vs long-press translucent genre wheel
      function startRandomPress(e) {
        if (e.type === "mousedown" && e.button !== 0) return;
        if (e.cancelable) e.preventDefault();
        pointerActive = true;
        els.randomBtn.classList.add("holding");
        fetchGenres();
        clearTimeout(pressTimer);
        pressTimer = setTimeout(() => {
          if (pointerActive) openWheel();
        }, 300);
      }

      function moveRandomPress(e) {
        if (!pointerActive && !wheelOpen) return;
        if (wheelOpen) {
          if (e.cancelable) e.preventDefault();
          const pt = e.touches && e.touches[0] ? e.touches[0] : e;
          updateWheelFromPoint(pt.clientX, pt.clientY);
        }
      }

      function endRandomPress(e) {
        if (!pointerActive && !wheelOpen) return;
        clearTimeout(pressTimer);
        els.randomBtn.classList.remove("holding");
        const wasWheel = wheelOpen;
        pointerActive = false;
        if (wasWheel) {
          if (e.changedTouches && e.changedTouches[0]) {
            updateWheelFromPoint(e.changedTouches[0].clientX, e.changedTouches[0].clientY);
          }
          closeWheel(true);
        } else {
          triggerRandomize(null);
        }
      }

      els.randomBtn.addEventListener("touchstart", startRandomPress, { passive: false });
      els.randomBtn.addEventListener("mousedown", startRandomPress);
      window.addEventListener("touchmove", moveRandomPress, { passive: false });
      window.addEventListener("mousemove", moveRandomPress);
      window.addEventListener("touchend", endRandomPress);
      window.addEventListener("touchcancel", () => {
        clearTimeout(pressTimer);
        pointerActive = false;
        els.randomBtn.classList.remove("holding");
        closeWheel(false);
      });
      window.addEventListener("mouseup", endRandomPress);
      els.wheelOverlay.addEventListener("click", (e) => {
        if (e.target === els.wheelOverlay) closeWheel(false);
      });

      // --- 1-tap genre tagging bottom sheet ---
      function renderColorPicker() {
        els.colorPicker.textContent = "";
        GENRE_COLORS.forEach((hex) => {
          const btn = document.createElement("button");
          btn.type = "button";
          btn.className = "c-dot" + (hex === selectedColor ? " active" : "");
          btn.style.background = hex;
          btn.setAttribute("aria-label", hex);
          btn.addEventListener("click", () => {
            selectedColor = hex;
            renderColorPicker();
          });
          els.colorPicker.appendChild(btn);
        });
      }

      function renderGenreSheet() {
        const curId = state && state.id ? state.id : null;
        if (curId) {
          els.genreSheetSub.textContent = `Canción actual: ${state.title || "Sin título"} — ${state.artist || ""}`;
        } else {
          els.genreSheetSub.textContent = "Pon una canción en Aeri para guardarla en un género";
        }

        els.genreList.textContent = "";
        (genreData.genres || []).forEach((g) => {
          const card = document.createElement("div");
          card.className = "g-card";

          const row = document.createElement("div");
          row.className = "g-row";

          const dot = document.createElement("span");
          dot.className = "g-dot";
          const softRgb = refineColorRgb(g.color || "#fb7185");
          dot.style.background = rgbaStr(softRgb, 0.85);
          row.appendChild(dot);

          const meta = document.createElement("div");
          meta.className = "g-meta";
          const name = document.createElement("div");
          name.className = "g-name";
          name.textContent = g.name;
          const cnt = document.createElement("div");
          cnt.className = "g-count";
          cnt.textContent = g.count === 1 ? "1 canción · ver lista" : `${g.count} canciones${g.count > 0 ? " · ver lista" : ""}`;
          meta.appendChild(name);
          meta.appendChild(cnt);
          meta.addEventListener("click", () => {
            if (g.count === 0) return;
            expandedGenreId = expandedGenreId === g.id ? null : g.id;
            renderGenreSheet();
          });
          row.appendChild(meta);

          const hasCurrent = Boolean(curId && (g.tracks || []).some((t) => t.id === curId));
          const tagBtn = document.createElement("button");
          tagBtn.type = "button";
          tagBtn.className = "g-tag-btn" + (hasCurrent ? " saved" : "");
          tagBtn.textContent = hasCurrent ? "✓ Guardada" : "+ Guardar";
          tagBtn.disabled = !curId;
          tagBtn.addEventListener("click", async () => {
            if (!curId) return;
            if (hasCurrent) {
              const res = await apiFetch(`/api/genres/${encodeURIComponent(g.id)}/tracks/${encodeURIComponent(curId)}`, { method: "DELETE" });
              if (res.ok) showToast(`Quitada de ${g.name}`);
            } else {
              const res = await apiFetch(`/api/genres/${encodeURIComponent(g.id)}/tracks`, {
                method: "POST",
                body: JSON.stringify({ current: true }),
              });
              if (res.ok) showToast(`Guardada en ${g.name}`);
            }
            await fetchGenres();
          });
          row.appendChild(tagBtn);

          if ((genreData.genres || []).length > 1) {
            const delBtn = document.createElement("button");
            delBtn.type = "button";
            delBtn.className = "q-btn danger";
            delBtn.title = "Eliminar género";
            delBtn.textContent = "✕";
            delBtn.addEventListener("click", async () => {
              const res = await apiFetch(`/api/genres/${encodeURIComponent(g.id)}`, { method: "DELETE" });
              if (res.ok) {
                showToast(`Eliminado ${g.name}`);
                await fetchGenres();
              }
            });
            row.appendChild(delBtn);
          }

          card.appendChild(row);

          if (expandedGenreId === g.id && (g.tracks || []).length > 0) {
            const tracksDiv = document.createElement("div");
            tracksDiv.className = "g-tracks";
            g.tracks.forEach((tr) => {
              const item = document.createElement("div");
              item.className = "g-track-item";
              const txt = document.createElement("span");
              txt.textContent = tr.artist ? `${tr.title} — ${tr.artist}` : tr.title;
              item.appendChild(txt);

              const rm = document.createElement("button");
              rm.type = "button";
              rm.className = "q-btn danger";
              rm.style.width = "26px";
              rm.style.height = "26px";
              rm.textContent = "✕";
              rm.addEventListener("click", async () => {
                await apiFetch(`/api/genres/${encodeURIComponent(g.id)}/tracks/${encodeURIComponent(tr.id)}`, { method: "DELETE" });
                await fetchGenres();
              });
              item.appendChild(rm);
              tracksDiv.appendChild(item);
            });
            card.appendChild(tracksDiv);
          }

          els.genreList.appendChild(card);
        });

        els.historyStatus.textContent = genreData.history_available
          ? `Historial de Aeri: ${genreData.history_count} canciones detectadas en history.db`
          : "Historial de Aeri: no detectado (puedes usar --history-db <ruta>)";
      }

      els.tagGenreBtn.addEventListener("click", async () => {
        renderColorPicker();
        await fetchGenres();
        renderGenreSheet();
        els.genreSheet.classList.remove("hidden");
      });

      els.closeGenreSheetBtn.addEventListener("click", () => {
        els.genreSheet.classList.add("hidden");
      });
      els.genreSheet.addEventListener("click", (e) => {
        if (e.target === els.genreSheet) els.genreSheet.classList.add("hidden");
      });

      els.createGenreBtn.addEventListener("click", async () => {
        const name = els.newGenreName.value.trim();
        if (!name) {
          showToast("Escribe un nombre");
          return;
        }
        const res = await apiFetch("/api/genres", {
          method: "POST",
          body: JSON.stringify({ name, color: selectedColor }),
        });
        const data = await res.json().catch(() => ({}));
        if (!res.ok) {
          showToast(data.error || "No se pudo crear");
          return;
        }
        els.newGenreName.value = "";
        showToast(`Género creado: ${name}`);
        await fetchGenres();
      });

      if ("serviceWorker" in navigator && window.isSecureContext) {
        navigator.serviceWorker.register("/sw.js").catch((err) => {
          console.error("No se pudo registrar el aviso sin conexión:", err);
        });
      }
      connectWs(true);
      fetchGenres();
    })();
