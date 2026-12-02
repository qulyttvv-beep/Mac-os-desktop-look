// Clients for the long-running PowerShell helpers.
//
//   live  (src/helper/host.ps1)  quick, interactive work: volume, media, mixer, microphone,
//                                 radios, theme, monitor brightness, the Windows-key hook and
//                                 the music levels for the wallpaper. Always running.
//   bulk  (src/helper/bulk.ps1)  slow batch work: the Start-menu app list, jumbo icons and
//                                 file descriptions. Started on demand, exits when idle.
//
// They are separate processes because each handles one request at a time: with a single
// helper, opening Control Center while icons were being extracted (or the app list was being
// rebuilt) waited seconds for every slider and often timed out empty.
const { spawn } = require('child_process');
const path = require('path');
const readline = require('readline');

const SCRIPTS = path.join(__dirname, '..', 'helper');

class Helper {
  constructor(script, { sticky = [], idleMs = 0, restart = true } = {}) {
    this.script = path.join(SCRIPTS, script);
    this.name = path.basename(script, '.ps1');
    this.stickyCmds = new Set(sticky); // switches (keyboard hook, audio loopback) replayed after a restart
    this.sticky = new Map();
    this.idleMs = idleMs;
    this.autoRestart = restart;
    this.proc = null;
    this.pending = new Map();
    this.nextId = 1;
    this.ready = null;
    this.stopped = false;
    this.idleTimer = null;
    this.retiring = false;
    this.onEvent = null; // unsolicited events from the helper (e.g. 'winkey')
    this.restarts = 0;
    this.startedAt = 0;
    this.log = (...a) => console.warn(...a); // replaced by the app's debug log
  }

  start() {
    if (this.ready) return this.ready;
    if (this.stopped) return Promise.resolve(false);
    this.startedAt = Date.now();
    this.ready = new Promise((resolve) => {
      let proc;
      try {
        proc = spawn(
          'powershell.exe',
          ['-NoLogo', '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', this.script],
          { windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'] }
        );
      } catch (e) {
        this.log(`[${this.name}] could not start:`, e.message);
        this.ready = null;
        return resolve(false);
      }
      this.proc = proc;
      // A write to a helper that just died must never take the app down with it.
      proc.stdin.on('error', () => {});
      proc.on('error', (e) => this.log(`[${this.name}] process error:`, e.message));
      const rl = readline.createInterface({ input: proc.stdout });
      rl.on('line', (line) => {
        let msg;
        try {
          msg = JSON.parse(line.replace(/^﻿/, ''));
        } catch {
          return;
        }
        if (msg.ready) {
          resolve(true);
          // a restarted helper gets its switches back
          for (const [cmd, args] of this.sticky) this.call(cmd, args).catch(() => {});
          return;
        }
        if (msg.event) {
          if (this.onEvent) this.onEvent(msg.event, msg);
          return;
        }
        const p = this.pending.get(msg.id);
        if (!p) return;
        this.pending.delete(msg.id);
        clearTimeout(p.timer);
        if (msg.ok) p.resolve(msg.data);
        else p.reject(new Error(msg.error || 'helper error'));
        this.armIdle();
      });
      proc.stderr.on('data', (d) => this.log(`[${this.name}]`, String(d).trim()));
      proc.on('exit', (code) => {
        resolve(false);
        for (const p of this.pending.values()) {
          clearTimeout(p.timer);
          p.reject(new Error('helper exited'));
        }
        this.pending.clear();
        if (this.proc === proc) {
          this.proc = null;
          this.ready = null;
        }
        const retired = this.retiring;
        this.retiring = false;
        if (this.stopped || retired || !this.autoRestart) return;
        this.log(`[${this.name}] exited with`, code);
        // The Windows key and music reactivity live in the live helper: bring it back. A
        // helper that ran fine for a while starts over with a fresh restart budget.
        if (Date.now() - this.startedAt > 60000) this.restarts = 0;
        if (this.restarts++ < 8) setTimeout(() => !this.stopped && !this.proc && this.start(), 1500 * this.restarts);
      });
    });
    return this.ready;
  }

  // Bulk helper: shut it down once it has had nothing to do for a while (it's restarted on
  // the next call), so the extra PowerShell process only exists while there's work.
  armIdle() {
    if (!this.idleMs) return;
    clearTimeout(this.idleTimer);
    if (this.pending.size) return;
    this.idleTimer = setTimeout(() => {
      if (this.pending.size || !this.proc) return;
      this.retiring = true;
      try {
        this.proc.stdin.end();
      } catch {
        /* ignore */
      }
    }, this.idleMs);
  }

  async call(cmd, args = {}, timeoutMs = 60000) {
    if (this.stickyCmds.has(cmd)) this.sticky.set(cmd, args);
    clearTimeout(this.idleTimer);
    const ok = await this.start();
    const proc = this.proc;
    if (!ok || !proc) throw new Error(`${this.name} helper unavailable`);
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error(`helper timeout: ${cmd}`));
        this.armIdle();
      }, timeoutMs);
      this.pending.set(id, { resolve, reject, timer });
      try {
        proc.stdin.write(JSON.stringify({ id, cmd, args }) + '\n');
      } catch (e) {
        clearTimeout(timer);
        this.pending.delete(id);
        reject(e);
      }
    });
  }

  stop() {
    this.stopped = true;
    clearTimeout(this.idleTimer);
    if (this.proc) {
      try {
        this.proc.stdin.end();
        this.proc.kill();
      } catch {
        /* ignore */
      }
    }
  }
}

const live = new Helper('host.ps1', { sticky: ['keys.enable', 'audio.listen'] });
const bulk = new Helper('bulk.ps1', { idleMs: 45000, restart: false });

module.exports = {
  live,
  bulk,
  set log(fn) {
    live.log = fn;
    bulk.log = fn;
  },
  stop() {
    live.stop();
    bulk.stop();
  },
};
