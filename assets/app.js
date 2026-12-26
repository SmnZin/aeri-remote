    (() => {
      const TOKEN_KEY = "aeri_remote_token";
      const OLED_KEY = "aeri_remote_oled";

      const $ = (id) => document.getElementById(id);

      const els = {
        ambient: $("ambient"),
        statusDot: $("statusDot"),
        statusText: $("statusText"),
        oledBtn: $("oledBtn"),
        queueTabBtn: $("queueTabBtn"),
        queueTabLabel: $("queueTabLabel"),
        offlineView: $("offlineView"),
        offlineTitle: $("offlineTitle"),
        offlineDesc: $("offlineDesc"),
        aeriSteps: $("aeriSteps"),
        nowView: $("nowView"),
        queueView: $("queueView"),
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
        restartBtn: $("restartBtn"),
        back10Btn: $("back10Btn"),
        fwd10Btn: $("fwd10Btn"),
        randomBtn: $("randomBtn"),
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
      let showQueue = false;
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
      let lastQueueKey = "";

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

      function updateViewVisibility() {
        if (!bridgeConnected) {
          els.offlineView.classList.remove("hidden");
          els.nowView.classList.add("hidden");
          els.queueView.classList.add("hidden");
          return;
        }
        els.offlineView.classList.add("hidden");
        if (showQueue) {
          els.nowView.classList.add("hidden");
          els.queueView.classList.remove("hidden");
          els.queueTabBtn.classList.add("active");
          els.queueTabLabel.textContent = "Repro.";
        } else {
          els.nowView.classList.remove("hidden");
          els.queueView.classList.add("hidden");
          els.queueTabBtn.classList.remove("active");
          const count = state && state.up_next ? state.up_next.length : 0;
          els.queueTabLabel.textContent = count > 0 ? `Cola (${count})` : "Cola";
        }
      }

      els.queueTabBtn.addEventListener("click", () => {
        showQueue = !showQueue;
        updateViewVisibility();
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

      function renderQueue(items) {
        const list = Array.isArray(items) ? items : [];
        els.queueCount.textContent = list.length === 1 ? "1 canción" : `${list.length} canciones`;
        const key = list.map((it) => `${it.index}:${it.id}:${it.title}`).join("|");
        if (key === lastQueueKey) return;
        lastQueueKey = key;

        els.queueList.textContent = "";
        if (list.length === 0) {
          const empty = document.createElement("div");
          empty.className = "empty-card";
          empty.textContent = "No hay próximas canciones en la cola.";
          els.queueList.appendChild(empty);
          return;
        }

        const firstIdx = list[0].index;

        list.forEach((item, pos) => {
          const row = document.createElement("div");
          row.className = "q-item";

          const main = document.createElement("div");
          main.className = "q-main";
          main.addEventListener("click", () => {
            sendCmd({ cmd: "jump", value: item.index, id: item.id });
            showQueue = false;
            updateViewVisibility();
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

          if (pos > 0) {
            const topBtn = document.createElement("button");
            topBtn.className = "q-btn";
            topBtn.type = "button";
            topBtn.title = "Poner siguiente";
            topBtn.textContent = "⤒";
            topBtn.addEventListener("click", (e) => {
              e.stopPropagation();
              sendCmd({ cmd: "move", value: item.index, to: firstIdx, id: item.id });
              showToast("Movida a siguiente");
            });
            actions.appendChild(topBtn);

            const upBtn = document.createElement("button");
            upBtn.className = "q-btn";
            upBtn.type = "button";
            upBtn.title = "Subir";
            upBtn.textContent = "↑";
            upBtn.addEventListener("click", (e) => {
              e.stopPropagation();
              sendCmd({ cmd: "move", value: item.index, to: list[pos - 1].index, id: item.id });
            });
            actions.appendChild(upBtn);
          }

          if (pos < list.length - 1) {
            const downBtn = document.createElement("button");
            downBtn.className = "q-btn";
            downBtn.type = "button";
            downBtn.title = "Bajar";
            downBtn.textContent = "↓";
            downBtn.addEventListener("click", (e) => {
              e.stopPropagation();
              sendCmd({ cmd: "move", value: item.index, to: list[pos + 1].index, id: item.id });
            });
            actions.appendChild(downBtn);
          }

          const rmBtn = document.createElement("button");
          rmBtn.className = "q-btn danger";
          rmBtn.type = "button";
          rmBtn.title = "Quitar";
          rmBtn.textContent = "✕";
          rmBtn.addEventListener("click", (e) => {
            e.stopPropagation();
            sendCmd({ cmd: "remove", value: item.index, id: item.id });
          });
          actions.appendChild(rmBtn);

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

        const hasTrack = Boolean(state.id || state.title);
        els.trackTitle.textContent = hasTrack ? (state.title || "Sin título") : "Nada reproduciéndose";
        els.trackArtist.textContent = hasTrack ? (state.artist || "") : "Pon una canción en Aeri";
        els.trackAlbum.textContent = state.album || "";

        const cover = state.cover_url || "";
        if (cover !== currentCoverUrl) {
          currentCoverUrl = cover;
          if (cover) {
            els.coverImg.src = cover;
            els.coverImg.classList.remove("hidden");
            els.coverPlaceholder.classList.add("hidden");
            els.ambient.style.backgroundImage = `url("${cover}")`;
          } else {
            els.coverImg.removeAttribute("src");
            els.coverImg.classList.add("hidden");
            els.coverPlaceholder.classList.remove("hidden");
            els.ambient.style.backgroundImage = "none";
          }
        }

        const playing = Boolean(state.playing);
        document.body.classList.toggle("paused", !playing);
        els.playIcon.classList.toggle("hidden", playing);
        els.pauseIcon.classList.toggle("hidden", !playing);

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
      els.playBtn.addEventListener("click", () => {
        if (state) {
          state.playing = !state.playing;
          document.body.classList.toggle("paused", !state.playing);
          els.playIcon.classList.toggle("hidden", state.playing);
          els.pauseIcon.classList.toggle("hidden", !state.playing);
          lastTickAt = Date.now();
        }
        sendCmd({ cmd: "toggle" });
      });

      els.nextBtn.addEventListener("click", () => sendCmd({ cmd: "next" }));
      els.prevBtn.addEventListener("click", () => sendCmd({ cmd: "prev" }));
      els.shuffleBtn.addEventListener("click", () => sendCmd({ cmd: "shuffle" }));
      els.repeatBtn.addEventListener("click", () => sendCmd({ cmd: "repeat" }));
      els.likeBtn.addEventListener("click", () => sendCmd({ cmd: "like" }));
      els.dislikeBtn.addEventListener("click", () => sendCmd({ cmd: "dislike" }));

      els.restartBtn.addEventListener("click", () => {
        localPos = 0;
        lastTickAt = Date.now();
        renderProgress();
        sendCmd({ cmd: "restart" });
      });

      els.back10Btn.addEventListener("click", () => {
        const target = Math.max(0, localPos - 10);
        localPos = target;
        lastTickAt = Date.now();
        renderProgress();
        sendCmd({ cmd: "seek", value: Math.floor(target) });
      });

      els.fwd10Btn.addEventListener("click", () => {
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

      // --- Randomizer & GTA-style radial genre wheel ---
      const GENRE_COLORS = ["#00d4ff", "#ff453a", "#bf5af2", "#30d158", "#ffd60a", "#ff9f0a", "#64d2ff", "#ff375f"];
      let genreData = { genres: [], history_available: false, history_count: 0, last_genre_id: null };
      let selectedColor = GENRE_COLORS[0];
      let expandedGenreId = null;
      let wheelOpen = false;
      let wheelSlices = [];
      let wheelHoverIdx = -1;
      let pressTimer = null;
      let pointerActive = false;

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

      async function fetchGenres() {
        try {
          const res = await apiFetch("/api/genres");
          if (res.ok) {
            genreData = await res.json();
            if (!els.genreSheet.classList.contains("hidden")) {
              renderGenreSheet();
            }
          }
        } catch {}
      }

      async function triggerRandomize(genreId) {
        try {
          const body = genreId ? JSON.stringify({ genre_id: genreId }) : "{}";
          const res = await apiFetch("/api/randomize", { method: "POST", body });
          const data = await res.json().catch(() => ({}));
          if (!res.ok) {
            showToast(data.error || "No se pudo cambiar de género");
            return;
          }
          genreData.last_genre_id = data.genre_id;
          const title = data.track && data.track.title ? data.track.title : "canción";
          if (data.repeat_all_warning) {
            showToast(`🎲 ${data.genre_name} · desactiva Repetir Todo para nueva radio`);
          } else {
            showToast(`🎲 ${data.genre_name} · ${title}`);
          }
        } catch {
          showToast("Sin conexión con el PC");
        }
      }

      function buildWheelSlices() {
        const list = (genreData.genres || []).map((g) => ({
          id: g.id,
          name: g.name,
          color: g.color || "#ff375f",
          count: g.count || 0,
        }));
        list.push({
          id: "historial",
          name: "Historial",
          color: "#64d2ff",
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

      function renderWheel() {
        wheelSlices = buildWheelSlices();
        const svg = els.wheelSvg;
        const ns = "http://www.w3.org/2000/svg";
        svg.textContent = "";

        const n = wheelSlices.length;
        const step = (Math.PI * 2) / n;
        const startOffset = -Math.PI / 2 - step / 2;

        wheelSlices.forEach((slice, idx) => {
          const a0 = startOffset + idx * step;
          const a1 = a0 + step;
          const mid = (a0 + a1) / 2;

          const g = document.createElementNS(ns, "g");
          g.setAttribute("class", "wheel-slice" + (slice.count === 0 ? " empty" : ""));
          g.dataset.idx = String(idx);

          const p = document.createElementNS(ns, "path");
          p.setAttribute("d", arcSlicePath(160, 160, 62, 148, a0 + 0.012, a1 - 0.012));
          p.setAttribute("fill", slice.color);
          p.setAttribute("fill-opacity", idx === wheelHoverIdx ? "0.95" : "0.62");
          g.appendChild(p);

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
        wheelHoverIdx = idx;
        const nodes = els.wheelSvg.querySelectorAll(".wheel-slice");
        nodes.forEach((node, i) => {
          const active = i === idx;
          node.classList.toggle("active", active);
          const path = node.querySelector("path");
          if (path) {
            path.setAttribute("fill-opacity", active ? "0.96" : "0.58");
          }
        });

        if (idx >= 0 && wheelSlices[idx]) {
          const s = wheelSlices[idx];
          els.wheelHub.style.borderColor = s.color;
          els.wheelHubTitle.textContent = s.name;
          if (s.id === "historial") {
            els.wheelHubSub.textContent = s.count > 0 ? `${s.count} en history.db` : "Sin history.db";
          } else {
            els.wheelHubSub.textContent = s.count === 0 ? "Vacío — usa la etiqueta" : s.count === 1 ? "1 canción" : `${s.count} canciones`;
          }
        } else {
          els.wheelHub.style.borderColor = "rgba(255,255,255,0.14)";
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

      // Pointer + touch handling for short-tap vs long-press GTA wheel
      function startRandomPress(e) {
        if (e.type === "mousedown" && e.button !== 0) return;
        if (e.cancelable) e.preventDefault();
        pointerActive = true;
        els.randomBtn.classList.add("holding");
        fetchGenres();
        clearTimeout(pressTimer);
        pressTimer = setTimeout(() => {
          if (pointerActive) openWheel();
        }, 310);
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
          dot.style.background = g.color || "#ff375f";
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
