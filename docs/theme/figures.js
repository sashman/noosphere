/* Noosphere's diagrams: the toggles, the step-throughs and the small
   animations, for every figure on a page (see figures.css). A figure that is
   not on the page is skipped. Shared by the docs and the overview page. */
(function () {
  if (!document.querySelector('.nf')) return;
  if (!document.getElementById('nf-defs')) {
    var d = document.createElement('div');
    d.id = 'nf-defs';
    d.innerHTML = '<svg width="0" height="0" style="position:absolute" aria-hidden="true" focusable="false">  <defs>    <marker id="arr" viewBox="0 0 10 10" refX="9" refY="5" markerUnits="userSpaceOnUse" markerWidth="11" markerHeight="11" orient="auto-start-reverse"><path d="M0 0L10 5L0 10z" class="mk"/></marker>    <marker id="arr-s" viewBox="0 0 10 10" refX="9" refY="5" markerUnits="userSpaceOnUse" markerWidth="11" markerHeight="11" orient="auto-start-reverse"><path d="M0 0L10 5L0 10z" class="mk-s"/></marker>    <symbol id="human" viewBox="0 0 36 40">      <circle cx="18" cy="11" r="8" fill="none" stroke="currentColor" stroke-width="2.25"/>      <path d="M3 38c0-10 6-16 15-16s15 6 15 16" fill="none" stroke="currentColor" stroke-width="2.25" stroke-linecap="round"/>    </symbol>  </defs></svg>';
    document.body.insertBefore(d.firstElementChild, document.body.firstChild);
  }
})();

(function () {
  var reduce = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  var NS = 'http://www.w3.org/2000/svg';

  /* segmented toggles */
  document.querySelectorAll('[data-toggle]').forEach(function (group) {
    var target = document.getElementById(group.dataset.toggle), attr = group.dataset.attr;
    group.addEventListener('click', function (e) {
      var b = e.target.closest('button'); if (!b) return;
      group.querySelectorAll('button').forEach(function (x) { x.setAttribute('aria-pressed', String(x === b)); });
      target.setAttribute(attr, b.value);
    });
  });

  /* ── architecture ── */
  (function () { if (!document.getElementById('ar-seg')) return;
    var V = [
      { id: 'session', b: 'Session', f: 'a person\'s session', w: ['Claude Code · Codex · opencode', 'plan mode → intent', 'optional headless ambassador'],
        door: ['the session itself', 'ambassador and worker in one'], ad: ['hooks + noosphere-mcp', 'stdio · approval dialog', 'project-level setup only'],
        human: 'in the session, at its next pause', hold: 'holds the plan up to 20 s', hold2: 'an urgent finding stops it',
        rows: [['Seam', 'the harness\'s hooks'], ['Sees', 'plans and turns'], ['Holds work', 'the plan, until all answer or 20 s'], ['Findings reach', 'the session, woken if idle'], ['Guide', 'docs/guides/connect/sessions.md']] },
      { id: 'queue', b: 'Rig or queue', f: 'an OpenRig rig, a Beads project', w: ['builder seat', 'reviewer seat', 'queue: tickets · missions'],
        door: ['ambassador seat', 'judges, tells the owning seat'], ad: ['noosphere rig · beads', 'reads the event feed', 'one work-queue driver'],
        human: 'OpenRig\'s human@host', hold: 'parks new work with its own block', hold2: '15 min backstop',
        rows: [['Seam', 'the factory\'s queue'], ['Sees', 'pieces of work as they start'], ['Holds work', 'yes, with the queue\'s own block'], ['Findings reach', 'the seat that owns the work'], ['Guide', 'docs/guides/connect/openrig.md · work-queues.md']] },
      { id: 'hosted', b: 'Hosted agents', f: 'hosted agents', w: ['Copilot on GitHub issues', 'Linear agents', 'Devin sessions'],
        door: ['the adapter speaks for it', 'with a judge: headless Claude'], ad: ['noosphere github · linear · devin', 'webhooks or polling', 'annotates by default'],
        human: 'on the issue, in the session', hold: 'a check run, a workflow state', hold2: 'Devin is steered, never held',
        rows: [['Seam', 'git host, tracker or vendor API'], ['Sees', 'work given to an agent'], ['Holds work', 'only if the org opts in'], ['Findings reach', 'where the work\'s people read'], ['Guide', 'docs/guides/connect/hosted-factories.md · devin.md']] },
      { id: 'mcp', b: 'Shared MCP', f: 'any factory with MCP', w: ['agent', 'agent', 'agent · any MCP client'],
        door: ['one endpoint, one participant', 'AGENTS.md: announce first'], ad: ['noosphere-mcp --listen', '/mcp · Streamable HTTP', 'token off loopback'],
        human: 'through the agent\'s reply', hold: 'holds only if the agent waits', hold2: 'sends approved: input_required',
        rows: [['Seam', 'the factory\'s MCP connectors'], ['Sees', 'what agents choose to announce'], ['Holds work', 'only if the agent waits'], ['Findings reach', 'the agent that asked'], ['Guide', 'docs/guides/connect/mcp.md']] },
      { id: 'gate', b: 'Framework gate', f: 'agents on a framework', w: ['LangGraph', 'OpenAI Agents SDK', 'Claude Agent SDK'],
        door: ['shim before each tool call', 'Python or TypeScript'], ad: ['noosphere gate', 'POST /gate or stdin', 'its allow grants nothing'],
        human: 'asked before a consequential call', hold: 'asks while a finding is open', hold2: 'the only block without a person',
        rows: [['Seam', 'the framework\'s check before acting'], ['Sees', 'each tool call'], ['Holds work', 'yes: ask, as the owner set'], ['Findings reach', 'whoever answers; a receipt goes back'], ['Guide', 'docs/guides/connect/gate.md']] },
      { id: 'bridge', b: 'Bridge · A2A', f: 'a private factory', w: ['orchestrator or lead', 'worker · reused folder', 'worker · reused folder'],
        door: ['bridge app, the factory\'s own', 'event id → messageId'], ad: ['/a2a on noosphere-mcp', 'signed Agent Card', 'tasks out, artifacts back'],
        human: 'the lead that owns the work', hold: 'never holds from outside', hold2: 'briefs can stay home: never',
        rows: [['Seam', 'the factory\'s own events'], ['Sees', 'work created, pull requests'], ['Holds work', 'only the factory\'s own gates'], ['Findings reach', 'the lead, never a worker'], ['Guide', 'docs/guides/connect/bridges.md · a2a.md']] },
      { id: 'observe', b: 'Observer', f: 'a factory that never announces', w: ['agents emitting OpenTelemetry', 'CI · CloudEvents'],
        door: ['no announcing needed', 'places only: repo · folders'], ad: ['noosphere observe', 'OTLP · CloudEvents', 'kept for a day'],
        human: 'others\' intents now reach it', hold: 'never holds', hold2: 'feeds the relevance check',
        rows: [['Seam', 'telemetry'], ['Sees', 'what happened, after the fact'], ['Holds work', 'never'], ['Findings reach', 'through its other integration'], ['Guide', 'docs/guides/connect/observe.md']] }
    ];
    var seg = document.getElementById('ar-seg'), wk = document.getElementById('ar-workers'), rows = document.getElementById('ar-rows');
    function txt(id, v) { document.getElementById(id).textContent = v; }
    function show(v) {
      seg.querySelectorAll('button').forEach(function (x) { x.setAttribute('aria-pressed', String(x.value === v.id)); });
      txt('ar-fname', v.f); txt('ar-door', v.door[0]); txt('ar-door-s', v.door[1]);
      txt('ar-ad', v.ad[0]); txt('ar-ad1', v.ad[1]); txt('ar-ad2', v.ad[2]);
      txt('ar-human', v.human); txt('ar-hold', v.hold); txt('ar-hold2', v.hold2);
      wk.textContent = '';
      var h = 150 / v.w.length;
      v.w.forEach(function (w, i) {
        var g = document.createElementNS(NS, 'g'); g.setAttribute('class', 'chip');
        var r = document.createElementNS(NS, 'rect'), t = document.createElementNS(NS, 'text');
        var y = 60 + i * (h + 8);
        r.setAttribute('x', 40); r.setAttribute('y', y); r.setAttribute('width', 280); r.setAttribute('height', h); r.setAttribute('rx', 12);
        t.setAttribute('x', 180); t.setAttribute('y', y + h / 2 + 4); t.setAttribute('text-anchor', 'middle'); t.textContent = w;
        g.appendChild(r); g.appendChild(t); wk.appendChild(g);
      });
      rows.textContent = '';
      v.rows.forEach(function (r) {
        var d = document.createElement('div'), dt = document.createElement('dt'), dd = document.createElement('dd');
        if (r[0] === 'Holds work') d.className = 'hold';
        dt.textContent = r[0]; dd.textContent = r[1]; d.appendChild(dt); d.appendChild(dd); rows.appendChild(d);
      });
    }
    V.forEach(function (v) {
      var b = document.createElement('button'); b.type = 'button'; b.value = v.id; b.textContent = v.b;
      b.addEventListener('click', function () { show(v); }); seg.appendChild(b);
    });
    show(V[0]);
  })();

  /* ── scenario ── */
  (function () { if (!document.getElementById('fig-scenario')) return;
    var svg = document.getElementById('fig-scenario'), layer = document.getElementById('sc-packets');
    var items = Array.prototype.slice.call(document.querySelectorAll('#sc-steps li'));
    var playBtn = document.getElementById('sc-play');
    var step = 1, run = 0, playing = !reduce;

    function wait(ms, id) { return new Promise(function (res) { setTimeout(function () { res(id === run); }, ms); }); }
    function fly(pts, ms, label, cls, id) {
      return new Promise(function (res) {
        if (reduce) { res(id === run); return; }
        var g = document.createElementNS(NS, 'g'); g.setAttribute('class', 'packet ' + (cls || ''));
        var c = document.createElementNS(NS, 'circle'); c.setAttribute('r', 7);
        var t = document.createElementNS(NS, 'text'); t.setAttribute('y', -13); t.setAttribute('text-anchor', 'middle'); t.textContent = label;
        g.appendChild(c); g.appendChild(t); layer.appendChild(g);
        var segs = [], total = 0, i;
        for (i = 1; i < pts.length; i++) { var d = Math.hypot(pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1]); segs.push(d); total += d; }
        var t0 = performance.now();
        function frame(now) {
          if (id !== run) { g.remove(); res(false); return; }
          var p = Math.max(0, Math.min(1, (now - t0) / ms));
          var e = p < 0.5 ? 2 * p * p : 1 - Math.pow(-2 * p + 2, 2) / 2;
          var dist = e * total, k = 0;
          while (k < segs.length - 1 && dist > segs[k]) { dist -= segs[k]; k++; }
          var f = segs[k] ? dist / segs[k] : 0;
          var x = pts[k][0] + (pts[k + 1][0] - pts[k][0]) * f, y = pts[k][1] + (pts[k + 1][1] - pts[k][1]) * f;
          g.setAttribute('transform', 'translate(' + x.toFixed(1) + ' ' + y.toFixed(1) + ')');
          if (p < 1) requestAnimationFrame(frame);
          else { setTimeout(function () { g.remove(); }, 220); res(true); }
        }
        frame(t0);
      });
    }
    var A2B = [[635, 170], [550, 170], [410, 170], [330, 170]];
    var WAKE = [[780, 301], [890, 301], [890, 214]];
    var script = [null,
      function (id) { return fly([[330, 170], [410, 170]], 1200, 'intent', '', id); },
      function (id) { return fly([[550, 170], [635, 170]], 1200, 'intent', '', id); },
      function (id) { return fly(A2B, 1800, 'finding', 'is-finding', id); },
      function (id) {
        return Promise.all([
          fly([[170, 170], [96, 170]], 1300, 'plan stopped', 'is-finding', id),
          fly([[715, 214], [715, 268]], 1100, 'note', '', id).then(function (ok) { return ok && fly(WAKE, 1200, 'wakes', 'is-finding', id); })
        ]).then(function (r) { return r[0] && r[1]; });
      },
      function (id) {
        return fly([[330, 170], [410, 170], [550, 170], [600, 170], [600, 301], [650, 301]], 2000, 'waiting', '', id)
          .then(function (ok) { return ok && fly(WAKE, 1200, 'wakes', 'is-finding', id); });
      }
    ];
    function go(n) {
      step = n; var id = ++run;
      while (layer.firstChild) layer.removeChild(layer.firstChild);
      svg.setAttribute('data-step', n);
      items.forEach(function (li, i) {
        li.classList.toggle('is-active', i === n - 1);
        li.firstElementChild.setAttribute('aria-current', i === n - 1 ? 'step' : 'false');
      });
      script[n](id).then(function (ok) {
        if (!ok || id !== run || !playing) return;
        return wait(n === 5 ? 2600 : 1500, id).then(function (still) { if (still && playing) go(n % 5 + 1); });
      });
    }
    function setPlaying(v) { playing = v; playBtn.textContent = v ? 'Pause' : 'Play'; playBtn.setAttribute('aria-pressed', String(v)); }
    document.getElementById('sc-prev').addEventListener('click', function () { setPlaying(false); go((step + 3) % 5 + 1); });
    document.getElementById('sc-next').addEventListener('click', function () { setPlaying(false); go(step % 5 + 1); });
    playBtn.addEventListener('click', function () { setPlaying(!playing); if (playing) go(step); });
    items.forEach(function (li, i) { li.firstElementChild.addEventListener('click', function () { setPlaying(false); go(i + 1); }); });
    setPlaying(playing);
    go(1);
  })();

  /* ── noise funnel ── */
  (function () { if (!document.getElementById('fig-noise')) return;
    var svg = document.getElementById('fig-noise'), layer = document.getElementById('nz-dots');
    var GX = [230, 410, 590, 770], END = 880, N = 72, ps = [], visible = true;
    function fate() { var r = Math.random(); return r < 0.44 ? 1 : r < 0.70 ? 2 : r < 0.86 ? 3 : r < 0.94 ? 4 : 5; }
    function spawn(p, scatter) {
      p.f = fate(); p.y = 62 + Math.random() * 176; p.o = 1; p.drop = 0; p.v = 62 + Math.random() * 36;
      var end = p.f < 5 ? GX[p.f - 1] - 10 : END;
      p.x = scatter ? 40 + Math.random() * (end - 44) : 10 + Math.random() * 30;
    }
    function draw(p) {
      var kept = p.f === 5 && p.x > 776;
      p.el.setAttribute('cx', p.x.toFixed(1)); p.el.setAttribute('cy', p.y.toFixed(1));
      p.el.setAttribute('r', kept ? 5.5 : 3.5); p.el.setAttribute('opacity', p.o.toFixed(2));
      p.el.setAttribute('class', kept ? 'kept' : '');
    }
    for (var i = 0; i < N; i++) {
      var p = { el: document.createElementNS(NS, 'circle') };
      spawn(p, true);
      if (p.f === 5 && p.x > 776) p.y = 150 + (p.y - 150) * Math.max(0, 1 - (p.x - 776) / 60);
      layer.appendChild(p.el); ps.push(p); draw(p);
    }
    if (reduce) return;
    if ('IntersectionObserver' in window) {
      new IntersectionObserver(function (en) { visible = en[0].isIntersecting; }).observe(svg);
    }
    var last = performance.now();
    function tick(now) {
      var dt = Math.min(0.05, (now - last) / 1000); last = now;
      if (visible && !document.hidden) {
        for (var j = 0; j < ps.length; j++) {
          var q = ps[j];
          if (q.f < 5 && q.x >= GX[q.f - 1] - 10) {
            q.drop += dt; q.y += 70 * dt; q.o = 1 - q.drop / 0.7;
            if (q.o <= 0) spawn(q, false);
          } else {
            q.x += q.v * dt;
            if (q.f === 5 && q.x > 776) q.y += (150 - q.y) * Math.min(1, dt * 2.6);
            if (q.x >= END) spawn(q, false);
          }
          draw(q);
        }
      }
      requestAnimationFrame(tick);
    }
    requestAnimationFrame(tick);
  })();

  /* ── relevance score ── */
  (function () { if (!document.getElementById('fig-rel')) return;
    var svg = document.getElementById('fig-rel'), bar = document.getElementById('rel-bar');
    var why = document.getElementById('rel-why'), out = document.getElementById('rel-out');
    var CASES = {
      same: { steps: [60, 300, 610], why: 'same repo · paths overlap · shared term: retry', out: "Delivered to Alice's ambassador, with the reasons attached." },
      diff: { steps: [60, 110, 170, 640], why: 'different repos · no shared terms · embedding: "retry wrapper" ≈ "backoff library"', out: 'Missed by the first build; caught once embeddings are added.' }
    };
    var timers = [];
    function play() {
      timers.forEach(clearTimeout); timers = [];
      var c = CASES[svg.getAttribute('data-case')];
      why.textContent = c.why; out.textContent = c.out;
      out.style.fill = svg.getAttribute('data-case') === 'diff' ? 'var(--finding)' : '';
      if (reduce) { bar.setAttribute('width', c.steps[c.steps.length - 1]); return; }
      bar.style.transition = 'none'; bar.setAttribute('width', 0);
      c.steps.forEach(function (w, i) {
        timers.push(setTimeout(function () { bar.style.transition = 'width 0.7s ease'; bar.setAttribute('width', w); }, 300 + i * 900));
      });
    }
    new MutationObserver(play).observe(svg, { attributes: true, attributeFilter: ['data-case'] });
    play();
  })();

  /* ── envelope and categories ── */
  (function () { if (!document.getElementById('cat-list')) return;
    var CATS = [
      { id: 'presence', from: "Bob's session", concerns: 'HTTP client work', body: 'A Claude Code session, reachable through the node on this machine.', desc: 'Who a participant is, what it is for, and how to reach its front door.' },
      { id: 'intent', from: "Bob's session", concerns: 'HTTP client', body: 'About to build a retry wrapper for the HTTP client.', desc: 'What a participant is about to build and what that touches.' },
      { id: 'in flight', from: "Alice's rig", concerns: 'retry library', body: 'A worker is building a retry library now.', desc: 'What a participant is working on at the moment.' },
      { id: 'decision', from: "Alice's rig", concerns: 'retry behaviour', body: 'Retries back off exponentially. Callers should build against that.', desc: 'A durable choice others should build against, such as an interface or a convention.' },
      { id: 'ask', from: "Bob's session", concerns: 'billing API', body: 'Who knows how the billing API limits request rates?', desc: 'A question or a need put to the mesh.' },
      { id: 'finding', from: "Alice's rig", concerns: 'retry wrapper, retry library', body: "Overlap. Bob's planned wrapper duplicates Alice's in-flight library. Recommendation: Bob consumes Alice's.", desc: 'The outcome of a conversation: an overlap, an incompatibility, or a chance to reuse.' },
      { id: 'receipt', from: "Bob's session", concerns: "Alice's finding", body: 'Waiting: holding the send() retry plan until retry-kit has a retry predicate and Retry-After support.', desc: 'Where the receiver stands on a message: nothing to say, accepted, declined, or waiting on the sender.' },
      { id: 'your own', open: true, from: 'any participant', concerns: 'whatever it defines', body: 'A category you add. Nodes that do not know it pass it on without interrupting anyone.', desc: 'Principle 8: the set is a starting point, and anyone can extend it.' }
    ];
    var list = document.getElementById('cat-list'), cur = 1, timer = null;
    var els = { from: document.getElementById('env-from'), cat: document.getElementById('env-cat'), concerns: document.getElementById('env-concerns'), body: document.getElementById('env-body'), desc: document.getElementById('cat-desc') };
    function show(i, flash) {
      cur = i; var c = CATS[i];
      els.from.textContent = c.from; els.cat.textContent = c.id; els.concerns.textContent = c.concerns; els.body.textContent = c.body; els.desc.textContent = c.desc;
      Array.prototype.forEach.call(list.children, function (b, k) { b.setAttribute('aria-pressed', String(k === i)); });
      if (flash) [els.from, els.cat, els.concerns, els.body].forEach(function (el) { el.classList.remove('flash'); void el.offsetWidth; el.classList.add('flash'); });
    }
    CATS.forEach(function (c, i) {
      var b = document.createElement('button'); b.type = 'button'; b.textContent = c.id; if (c.open) b.className = 'is-open';
      b.addEventListener('click', function () { if (timer) { clearInterval(timer); timer = null; } show(i, true); });
      list.appendChild(b);
    });
    show(1, false);
    if (!reduce) timer = setInterval(function () { show((cur + 1) % CATS.length, true); }, 3200);
  })();

  /* ── layered configuration ── */
  (function () { if (!document.getElementById('layer-stack')) return;
    var KEYS = [['participation', 'participate'], ['wait', 'wait-window-secs'], ['sends', 'session-sends'], ['wake', 'wake-idle-session'], ['woken', 'woken-turn'], ['share', 'share-plans'], ['threshold', 'relevance-threshold']];
    var LAYERS = [
      { id: 'instance', name: 'Instance', who: 'one factory or agent', on: true, vals: { wait: '0 (never hold)', threshold: '0.4' } },
      { id: 'user', name: 'User', who: 'one person', on: true, vals: { participation: 'true', wake: 'false' } },
      { id: 'org', name: 'Organisation', who: 'policy for everyone', on: true, vals: { wait: '60', share: 'never' } },
      { id: 'default', name: 'Built-in defaults', who: 'always present', on: true, fixed: true, vals: { participation: 'false (opt in)', wait: '20', sends: 'ask', wake: 'true', woken: 'report-only', share: 'on-match', threshold: '0.25' } }
    ];
    var label = {}; KEYS.forEach(function (k) { label[k[0]] = k[1]; });
    var stack = document.getElementById('layer-stack'), body = document.getElementById('eff-body'), prev = {};
    LAYERS.forEach(function (L) {
      var card = document.createElement('div'); card.className = 'layer is-on'; L.card = card;
      var head = document.createElement(L.fixed ? 'div' : 'label'); head.className = 'layer-head';
      if (!L.fixed) {
        var cb = document.createElement('input'); cb.type = 'checkbox'; cb.checked = true; cb.id = 'layer-' + L.id;
        cb.addEventListener('change', function () { L.on = cb.checked; card.classList.toggle('is-on', L.on); render(true); });
        head.appendChild(cb);
      }
      var nm = document.createElement('span'); nm.textContent = L.name; head.appendChild(nm);
      var who = document.createElement('small'); who.textContent = L.who; head.appendChild(who);
      var ul = document.createElement('ul'); ul.className = 'layer-vals';
      Object.keys(L.vals).forEach(function (k) { var li = document.createElement('li'); li.textContent = label[k].toLowerCase() + ': ' + L.vals[k]; ul.appendChild(li); });
      card.appendChild(head); card.appendChild(ul); stack.appendChild(card);
    });
    var note = document.createElement('span'); note.className = 'stack-note'; note.textContent = 'Least specific'; stack.appendChild(note);
    function render(flash) {
      body.textContent = '';
      KEYS.forEach(function (k) {
        var src = LAYERS.filter(function (L) { return L.on && L.vals[k[0]] !== undefined; })[0];
        var tr = document.createElement('tr'), th = document.createElement('th'), td = document.createElement('td');
        th.scope = 'row'; th.textContent = k[1];
        var v = document.createElement('strong'); v.textContent = src.vals[k[0]];
        var o = document.createElement('span'); o.className = 'origin'; o.textContent = 'from ' + src.name.toLowerCase();
        td.appendChild(v); td.appendChild(document.createElement('br')); td.appendChild(o);
        tr.appendChild(th); tr.appendChild(td); body.appendChild(tr);
        if (flash && prev[k[0]] !== src.id) tr.classList.add('flash');
        prev[k[0]] = src.id;
      });
    }
    render(false);
  })();
})();

