// Keeps a connection to Mac Desktop (its native messaging host): the app's equalizer
// settings land in chrome.storage for every tab, and the popup's changes go to the app.
let port = null;

function connect() {
  if (port) return;
  try {
    port = chrome.runtime.connectNative("com.macdesktop.eq");
  } catch (e) {
    port = null;
    return;
  }
  port.onMessage.addListener((m) => {
    if (m && m.eq && typeof m.eq === "object") chrome.storage.local.set({ eq: m.eq });
    chrome.storage.local.set({ app: true });
  });
  port.onDisconnect.addListener(() => {
    void chrome.runtime.lastError;
    port = null;
    chrome.storage.local.set({ app: false });
  });
}

chrome.runtime.onStartup.addListener(connect);
chrome.runtime.onInstalled.addListener(() => {
  chrome.alarms.create("reconnect", { periodInMinutes: 1 });
  connect();
});
chrome.alarms.onAlarm.addListener(connect);
chrome.runtime.onMessage.addListener((m, _sender, reply) => {
  connect();
  if (m && m.set && port) port.postMessage({ eq: m.set });
  reply({ app: !!port });
});
connect();
