/* Forge 本地 UI 审查脚本（随应用打包，不请求任何外部服务）。
 * 注入到原型 / UI 设计稿 iframe 里运行：父页面通过 postMessage 发送
 *   { type: "forge-ui-audit-run" }
 *   { type: "forge-ui-audit-highlight", index }
 *   { type: "forge-ui-audit-clear" }
 * 脚本扫描 DOM 后回传 { type: "forge-ui-audit-result", issues: [...] }。
 * 审查规则：对比度不足 / 缺 alt 与 ARIA / 横向溢出 / 点击区过小 / 固定宽度破坏响应式。
 */
(function () {
  if (window.__forgeUiAuditLoaded) return;
  window.__forgeUiAuditLoaded = true;

  var MAX_ISSUES_PER_RULE = 20;
  var MIN_TARGET_PX = 32;
  var FIXED_WIDTH_PX = 480;

  var auditElements = [];
  var lastHighlight = null;
  var lastHighlightLabel = null;

  function post(msg) {
    try {
      (window.parent || window).postMessage(msg, "*");
    } catch (e) {}
  }

  /* ---------- 颜色与对比度 ---------- */
  function parseColor(str) {
    if (!str) return null;
    var s = String(str).trim().toLowerCase();
    if (s === "transparent" || s === "none") return { r: 0, g: 0, b: 0, a: 0 };
    var m = s.match(/^#([0-9a-f]{3,8})$/);
    if (m) {
      var h = m[1];
      if (h.length === 3 || h.length === 4) {
        return {
          r: parseInt(h[0] + h[0], 16),
          g: parseInt(h[1] + h[1], 16),
          b: parseInt(h[2] + h[2], 16),
          a: h.length === 4 ? parseInt(h[3] + h[3], 16) / 255 : 1,
        };
      }
      if (h.length === 6 || h.length === 8) {
        return {
          r: parseInt(h.slice(0, 2), 16),
          g: parseInt(h.slice(2, 4), 16),
          b: parseInt(h.slice(4, 6), 16),
          a: h.length === 8 ? parseInt(h.slice(6, 8), 16) / 255 : 1,
        };
      }
    }
    var rgb = s.match(/^rgba?\(([^)]+)\)$/);
    if (rgb) {
      var parts = rgb[1].split(/[,\s/]+/).filter(Boolean).map(Number);
      if (parts.length >= 3 && parts.slice(0, 3).every(function (n) { return isFinite(n); })) {
        return { r: parts[0], g: parts[1], b: parts[2], a: parts.length > 3 && isFinite(parts[3]) ? parts[3] : 1 };
      }
    }
    return null;
  }

  function blend(fg, bg) {
    var a = fg.a == null ? 1 : Math.max(0, Math.min(1, fg.a));
    return {
      r: fg.r * a + bg.r * (1 - a),
      g: fg.g * a + bg.g * (1 - a),
      b: fg.b * a + bg.b * (1 - a),
      a: 1,
    };
  }

  function luminance(c) {
    function ch(v) {
      v = v / 255;
      return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4);
    }
    return 0.2126 * ch(c.r) + 0.7152 * ch(c.g) + 0.0722 * ch(c.b);
  }

  function contrastRatio(fg, bg) {
    var l1 = luminance(fg);
    var l2 = luminance(bg);
    var hi = Math.max(l1, l2);
    var lo = Math.min(l1, l2);
    return (hi + 0.05) / (lo + 0.05);
  }

  function effectiveBackground(el) {
    var cur = el;
    var layers = [];
    while (cur && cur.nodeType === 1) {
      var cs = getComputedStyle(cur);
      var bg = parseColor(cs.backgroundColor);
      if (bg && bg.a > 0.01) {
        layers.push(bg);
        if (bg.a >= 0.99) break;
      }
      cur = cur.parentElement;
    }
    var base = { r: 255, g: 255, b: 255, a: 1 };
    for (var i = layers.length - 1; i >= 0; i--) {
      base = blend(layers[i], base);
    }
    return base;
  }

  /* ---------- 元素信息 ---------- */
  function selectorFor(el) {
    if (!el || el.nodeType !== 1) return "";
    if (el.id) return "#" + el.id;
    var parts = [];
    var cur = el;
    var depth = 0;
    while (cur && cur.nodeType === 1 && depth < 4) {
      var tag = cur.tagName.toLowerCase();
      var cls = "";
      try {
        var list = (cur.className && typeof cur.className === "string" ? cur.className : "")
          .trim()
          .split(/\s+/)
          .filter(Boolean)
          .slice(0, 2);
        if (list.length) cls = "." + list.join(".");
      } catch (e) {}
      parts.unshift(tag + cls);
      if (cur.id) {
        parts[0] = "#" + cur.id;
        break;
      }
      cur = cur.parentElement;
      depth++;
    }
    return parts.join(" > ");
  }

  function rectOf(el) {
    var r = el.getBoundingClientRect();
    return {
      x: Math.round(r.left),
      y: Math.round(r.top),
      width: Math.round(r.width),
      height: Math.round(r.height),
    };
  }

  function snippetOf(el) {
    try {
      var html = el.outerHTML || "";
      return html.replace(/\s+/g, " ").slice(0, 220);
    } catch (e) {
      return "";
    }
  }

  function textOf(el) {
    var t = (el.innerText || el.textContent || "").replace(/\s+/g, " ").trim();
    return t.slice(0, 60);
  }

  function isVisible(el) {
    if (!el || el.nodeType !== 1) return false;
    var tag = el.tagName;
    if (/^(SCRIPT|STYLE|NOSCRIPT|META|LINK|TEMPLATE|HEAD|TITLE)$/i.test(tag)) return false;
    var cs = getComputedStyle(el);
    if (cs.display === "none" || cs.visibility === "hidden" || cs.visibility === "collapse") return false;
    if (Number(cs.opacity) === 0) return false;
    var r = el.getBoundingClientRect();
    if (r.width < 1 || r.height < 1) return false;
    if (r.bottom < -2000 || r.top > (window.innerHeight || 99999) + 4000) {
      /* 仍然在 DOM 里，可能滚动可见；只过滤掉完全在文档外的极端元素 */
      if (r.width < 1 || r.height < 1) return false;
    }
    return true;
  }

  function addIssue(list, rule, severity, title, message, suggestion, el, extra) {
    var count = list.filter(function (x) { return x.rule === rule; }).length;
    if (count >= MAX_ISSUES_PER_RULE) return;
    var idx = auditElements.length;
    auditElements.push(el);
    try {
      el.setAttribute("data-forge-audit-index", String(idx));
    } catch (e) {}
    var issue = {
      index: idx,
      rule: rule,
      severity: severity || "warn",
      title: title,
      message: message,
      suggestion: suggestion,
      selector: selectorFor(el),
      tag: el.tagName.toLowerCase(),
      text: textOf(el),
      rect: rectOf(el),
      snippet: snippetOf(el),
    };
    if (extra) {
      for (var k in extra) {
        if (Object.prototype.hasOwnProperty.call(extra, k)) issue[k] = extra[k];
      }
    }
    list.push(issue);
  }

  /* ---------- 规则 1：对比度不足 ---------- */
  function ruleContrast(issues) {
    var all = document.querySelectorAll("body *");
    for (var i = 0; i < all.length && i < 1500; i++) {
      var el = all[i];
      if (!isVisible(el)) continue;
      if (el.closest("svg")) continue;
      // 只看直接包含文本的元素，避免把容器重复报告
      var ownText = "";
      for (var n = 0; n < el.childNodes.length; n++) {
        var child = el.childNodes[n];
        if (child.nodeType === 3) ownText += child.nodeValue || "";
      }
      ownText = ownText.replace(/\s+/g, " ").trim();
      if (!ownText) continue;
      var cs = getComputedStyle(el);
      var fg = parseColor(cs.color);
      if (!fg) continue;
      var bg = effectiveBackground(el);
      fg = blend(fg, bg);
      var ratio = contrastRatio(fg, bg);
      var fontSize = parseFloat(cs.fontSize) || 16;
      var bold = (parseInt(cs.fontWeight, 10) || 400) >= 700;
      var large = fontSize >= 24 || (fontSize >= 18.66 && bold);
      var need = large ? 3.0 : 4.5;
      if (ratio + 0.01 < need) {
        addIssue(
          issues,
          "contrast",
          "error",
          "对比度不足",
          "「" + ownText.slice(0, 24) + "」文字对比度 " + ratio.toFixed(2) + ":1（至少 " + need + ":1）",
          "调深文字颜色或调浅背景色；正文建议对比度 ≥ 4.5:1，大号标题 ≥ 3:1。",
          el,
          {
            contrast: Number(ratio.toFixed(2)),
            requiredContrast: need,
            color: cs.color,
            background: "rgb(" + Math.round(bg.r) + ", " + Math.round(bg.g) + ", " + Math.round(bg.b) + ")",
          }
        );
      }
    }
  }

  /* ---------- 规则 2：缺 alt / ARIA ---------- */
  function ruleAltAria(issues) {
    var imgs = document.querySelectorAll("img");
    for (var i = 0; i < imgs.length; i++) {
      var img = imgs[i];
      if (!isVisible(img)) continue;
      if (!img.hasAttribute("alt")) {
        addIssue(
          issues,
          "image-alt",
          "error",
          "图片缺少 alt",
          "图片 " + (img.getAttribute("src") || "(无 src)").slice(0, 60) + " 没有 alt 属性",
          "给信息图片写简短 alt；纯装饰图片写 alt=\"\"。",
          img
        );
      }
    }
    var interactive = document.querySelectorAll("button, [role='button'], a[href], [onclick]");
    for (var j = 0; j < interactive.length; j++) {
      var el = interactive[j];
      if (!isVisible(el)) continue;
      var name = (el.getAttribute("aria-label") || el.getAttribute("aria-labelledby") || el.getAttribute("title") || el.innerText || el.textContent || "").trim();
      if (!name) {
        addIssue(
          issues,
          "aria-name",
          "error",
          "可点击元素缺少可访问名称",
          "<" + el.tagName.toLowerCase() + "> 没有文字、aria-label 或 title",
          "给按钮 / 链接补充可见文字，或加 aria-label 描述操作。",
          el
        );
      }
    }
    var inputs = document.querySelectorAll("input:not([type='hidden']):not([type='submit']):not([type='button']):not([type='reset']), select, textarea");
    for (var k = 0; k < inputs.length; k++) {
      var input = inputs[k];
      if (!isVisible(input)) continue;
      var hasAria = input.getAttribute("aria-label") || input.getAttribute("aria-labelledby") || input.getAttribute("title");
      var labelled = false;
      if (input.id) {
        try {
          labelled = !!document.querySelector('label[for="' + input.id.replace(/"/g, '\\"') + '"]');
        } catch (e) {}
      }
      if (!labelled) labelled = !!input.closest("label");
      if (!hasAria && !labelled) {
        addIssue(
          issues,
          "form-label",
          "warn",
          "表单控件缺少标签",
          (input.getAttribute("placeholder") || input.tagName.toLowerCase()) + " 没有关联 label / aria-label",
          "用 <label for> 关联，或补充 aria-label；placeholder 不能替代标签。",
          input
        );
      }
    }
  }

  /* ---------- 规则 3：横向溢出 ---------- */
  function ruleOverflow(issues) {
    var doc = document.documentElement;
    var vw = window.innerWidth || doc.clientWidth || 0;
    if (doc.scrollWidth > vw + 2) {
      // 找一个真实溢出的元素作为定位锚点
      var offenders = [];
      var all = document.querySelectorAll("body *");
      for (var i = 0; i < all.length && i < 1500; i++) {
        var el = all[i];
        if (!isVisible(el)) continue;
        var r = el.getBoundingClientRect();
        if (r.right > vw + 2 && r.width > 0) {
          var cs = getComputedStyle(el);
          if (cs.position === "fixed") continue;
          if (el.scrollWidth > el.clientWidth + 2 && cs.overflowX !== "visible") continue;
          offenders.push({ el: el, over: r.right - vw });
        }
      }
      offenders.sort(function (a, b) { return b.over - a.over; });
      if (offenders.length) {
        for (var j = 0; j < Math.min(offenders.length, 6); j++) {
          addIssue(
            issues,
            "overflow",
            "error",
            "横向溢出",
            "页面横向可滚动（超出 " + (doc.scrollWidth - vw) + "px），该元素超出右边界 " + Math.round(offenders[j].over) + "px",
            "给容器加 max-width: 100% / overflow-x: hidden，或用自适应宽度替代固定宽度。",
            offenders[j].el
          );
        }
      } else {
        var anchor = document.body || doc;
        addIssue(
          issues,
          "overflow",
          "error",
          "横向溢出",
          "页面横向可滚动（内容宽 " + doc.scrollWidth + "px，视口 " + vw + "px）",
          "检查最宽的容器 / 图片 / 长文本，改为 max-width: 100% 并允许换行。",
          anchor
        );
      }
    }
  }

  /* ---------- 规则 4：点击区过小 ---------- */
  function ruleTapTarget(issues) {
    var clickable = document.querySelectorAll("a[href], button, [role='button'], input[type='button'], input[type='submit'], [onclick], [tabindex='0']");
    for (var i = 0; i < clickable.length; i++) {
      var el = clickable[i];
      if (!isVisible(el)) continue;
      var r = el.getBoundingClientRect();
      if (r.width < MIN_TARGET_PX || r.height < MIN_TARGET_PX) {
        addIssue(
          issues,
          "tap-target",
          "warn",
          "点击区过小",
          "可点击元素尺寸 " + Math.round(r.width) + "×" + Math.round(r.height) + "px（建议至少 " + MIN_TARGET_PX + "×" + MIN_TARGET_PX + "px）",
          "增加 padding / min-width / min-height（建议移动端 44×44px），或扩大可点击父元素。",
          el,
          { width: Math.round(r.width), height: Math.round(r.height) }
        );
      }
    }
  }

  /* ---------- 规则 5：固定宽度破坏响应式 ---------- */
  function ruleResponsive(issues) {
    var seen = {};
    function report(selector, el, detail) {
      var key = selector + "|" + detail;
      if (seen[key]) return;
      seen[key] = true;
      addIssue(
        issues,
        "fixed-width",
        "warn",
        "固定宽度破坏响应式",
        detail,
        "改用 max-width / 百分比 / minmax 栅格，并补 @media 断点；图片加 max-width: 100%。",
        el || document.body,
        { cssSelector: selector }
      );
    }
    // 内联固定宽度
    var all = document.querySelectorAll("[style]");
    for (var i = 0; i < all.length; i++) {
      var el = all[i];
      if (!isVisible(el)) continue;
      var inline = el.getAttribute("style") || "";
      var m = inline.match(/(?:^|;)\s*width\s*:\s*(\d+(?:\.\d+)?)px/i);
      if (m && Number(m[1]) >= FIXED_WIDTH_PX && !/max-width\s*:/i.test(inline)) {
        report(selectorFor(el), el, "元素内联固定宽度 " + m[1] + "px，缺少 max-width");
      }
    }
    // stylesheet 里的固定宽度规则（跳过 @media 内的规则）
    for (var s = 0; s < document.styleSheets.length; s++) {
      var rules = null;
      try {
        rules = document.styleSheets[s].cssRules;
      } catch (e) {
        continue;
      }
      if (!rules) continue;
      for (var r = 0; r < rules.length; r++) {
        var rule = rules[r];
        if (rule.type !== 1 || !rule.style) continue; // 只看普通样式规则
        var w = rule.style.width || "";
        if (!/px$/i.test(w)) continue;
        var px = parseFloat(w);
        if (!(px >= FIXED_WIDTH_PX)) continue;
        if (rule.style.maxWidth) continue;
        var sel = rule.selectorText || "";
        if (!sel) continue;
        var target = null;
        try {
          target = document.querySelector(sel);
        } catch (e) {}
        if (!target || !isVisible(target)) continue;
        // 已经由 inline 报告过的跳过
        if (seen[selectorFor(target) + "|元素内联固定宽度 " + px + "px，缺少 max-width"]) continue;
        report(sel, target, "样式表规则 " + sel + " 固定 width:" + w + "，缺少 max-width");
      }
    }
  }

  function runAudit(requestId) {
    // 清理旧标记与高亮
    try {
      var old = document.querySelectorAll("[data-forge-audit-index]");
      for (var i = 0; i < old.length; i++) old[i].removeAttribute("data-forge-audit-index");
    } catch (e) {}
    clearHighlight();
    auditElements = [];
    var issues = [];
    ruleContrast(issues);
    ruleAltAria(issues);
    ruleOverflow(issues);
    ruleTapTarget(issues);
    ruleResponsive(issues);
    var counts = {};
    issues.forEach(function (it) {
      counts[it.rule] = (counts[it.rule] || 0) + 1;
    });
    post({
      type: "forge-ui-audit-result",
      requestId: requestId || "",
      issues: issues,
      total: issues.length,
      counts: counts,
      width: window.innerWidth,
      height: window.innerHeight,
      url: location.href === "about:blank" ? "data:" : location.href,
    });
  }

  /* ---------- 高亮定位 ---------- */
  function clearHighlight() {
    if (lastHighlight && lastHighlight.parentNode) lastHighlight.parentNode.removeChild(lastHighlight);
    if (lastHighlightLabel && lastHighlightLabel.parentNode) lastHighlightLabel.parentNode.removeChild(lastHighlightLabel);
    lastHighlight = null;
    lastHighlightLabel = null;
  }

  function highlight(index, label) {
    clearHighlight();
    var el = auditElements[Number(index)];
    if (!el) {
      try {
        el = document.querySelector('[data-forge-audit-index="' + Number(index) + '"]');
      } catch (e) {}
    }
    if (!el) {
      post({ type: "forge-ui-audit-highlight-miss", index: Number(index) });
      return;
    }
    try {
      el.scrollIntoView({ block: "center", inline: "center", behavior: "auto" });
    } catch (e) {
      try { el.scrollIntoView(); } catch (e2) {}
    }
    var r = el.getBoundingClientRect();
    var box = document.createElement("div");
    box.style.cssText = [
      "position:fixed",
      "left:" + Math.max(0, r.left - 3) + "px",
      "top:" + Math.max(0, r.top - 3) + "px",
      "width:" + Math.max(6, r.width + 6) + "px",
      "height:" + Math.max(6, r.height + 6) + "px",
      "border:2px solid #ff3b30",
      "background:rgba(255,59,48,0.14)",
      "border-radius:4px",
      "pointer-events:none",
      "z-index:2147483646",
      "box-sizing:border-box",
    ].join(";");
    box.setAttribute("data-forge-audit-highlight", "1");
    document.documentElement.appendChild(box);
    lastHighlight = box;

    var tag = document.createElement("div");
    tag.textContent = label || selectorFor(el);
    tag.style.cssText = [
      "position:fixed",
      "left:" + Math.max(4, Math.min(r.left, (window.innerWidth || 300) - 180)) + "px",
      "top:" + Math.max(4, r.top - 26) + "px",
      "max-width:260px",
      "padding:2px 8px",
      "font:12px/1.4 -apple-system,BlinkMacSystemFont,sans-serif",
      "color:#fff",
      "background:#ff3b30",
      "border-radius:4px",
      "pointer-events:none",
      "z-index:2147483647",
      "white-space:nowrap",
      "overflow:hidden",
      "text-overflow:ellipsis",
    ].join(";");
    tag.setAttribute("data-forge-audit-highlight", "1");
    document.documentElement.appendChild(tag);
    lastHighlightLabel = tag;
    post({ type: "forge-ui-audit-highlighted", index: Number(index), rect: rectOf(el) });
  }

  window.addEventListener("message", function (ev) {
    var d = ev && ev.data;
    if (!d || typeof d !== "object") return;
    if (d.type === "forge-ui-audit-run") {
      setTimeout(function () {
        try {
          runAudit(d.requestId);
        } catch (e) {
          post({ type: "forge-ui-audit-result", requestId: d.requestId || "", issues: [], total: 0, error: String(e) });
        }
      }, 20);
    } else if (d.type === "forge-ui-audit-highlight") {
      highlight(d.index, d.label);
    } else if (d.type === "forge-ui-audit-clear") {
      clearHighlight();
    }
  });

  // 供父页面 / 调试直接检查规则是否加载
  window.__forgeUiAudit = {
    runAudit: runAudit,
    parseColor: parseColor,
    contrastRatio: contrastRatio,
    rules: ["contrast", "image-alt", "aria-name", "form-label", "overflow", "tap-target", "fixed-width"],
  };
})();
