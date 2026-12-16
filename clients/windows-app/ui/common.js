/* Orbit WebView2 IPC bridge (strict v1 envelope, zero inline handlers) */
(function () {
  "use strict";
  let nextId = 1;
  const listeners = new Set();

  function post(type, data) {
    const msg = {
      v: 1,
      type: String(type),
      id: "ui_" + nextId++,
      data: data === undefined ? {} : data
    };
    if (window.chrome && window.chrome.webview) {
      window.chrome.webview.postMessage(msg);
    }
  }

  function onMessage(fn) {
    listeners.add(fn);
    return function () { listeners.delete(fn); };
  }

  if (window.chrome && window.chrome.webview) {
    window.chrome.webview.addEventListener("message", function (ev) {
      const msg = ev.data;
      if (!msg || msg.v !== 1 || typeof msg.type !== "string") return;
      listeners.forEach(function (fn) { fn(msg); });
    });
  }

  function byId(id) {
    return document.getElementById(id);
  }

  function el(tag, attrs, children) {
    const node = document.createElement(tag);
    if (attrs) {
      Object.keys(attrs).forEach(function (k) {
        if (k === "class") node.className = attrs[k];
        else if (k === "text") node.textContent = attrs[k];
        else node.setAttribute(k, attrs[k]);
      });
    }
    if (children) {
      children.forEach(function (c) {
        if (typeof c === "string") node.appendChild(document.createTextNode(c));
        else if (c) node.appendChild(c);
      });
    }
    return node;
  }

  window.OrbitUI = { post: post, onMessage: onMessage, byId: byId, el: el };
  window.FreefallUI = window.OrbitUI;
  document.addEventListener("DOMContentLoaded", function () {
    post("ready", {});
  });
})();
