'use client';

import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { X } from "lucide-react";

export default function SettingsPage() {
  return (
    <main className="flex h-screen flex-col select-text bg-neutral-100 text-neutral-900">
      <header className="flex items-center justify-between border-b border-neutral-200 bg-white/70 px-5 py-3.5 backdrop-blur-xl">
        <div>
          <h1 className="text-[17px] font-semibold">WinSpotlight Settings</h1>
          <p className="text-xs text-neutral-500">Configure WinSpotlight</p>
        </div>
        <button
          type="button"
          aria-label="Close settings"
          onClick={() => getCurrentWindow().close()}
          className="flex size-8 items-center justify-center rounded-lg text-neutral-500 transition-colors hover:bg-neutral-200/70 hover:text-neutral-700"
        >
          <X className="size-4.5" />
        </button>
      </header>

      <div className="flex-1 overflow-y-auto px-5 py-5">
        <section>
          <h2 className="mb-2 text-xs font-semibold tracking-wide text-neutral-500 uppercase">
            Search
          </h2>
          <div className="rounded-2xl border border-neutral-200 bg-white p-4">
            <div className="flex items-center justify-between gap-3">
              <div>
                <p className="text-sm font-medium">Show app icons</p>
                <p className="text-xs text-neutral-500">
                  Extracts icons from installed applications
                </p>
              </div>
              <span className="text-xs text-neutral-400">Always on</span>
            </div>
            <div className="mt-4 h-px bg-neutral-100" />
            <div className="mt-4 flex items-center justify-between gap-3">
              <div>
                <p className="text-sm font-medium">Clipboard history</p>
                <p className="text-xs text-neutral-500">
                  Tracks recent text copied to the clipboard
                </p>
              </div>
              <span className="text-xs text-neutral-400">Always on</span>
            </div>
          </div>
        </section>

        <section className="mt-6">
          <h2 className="mb-2 text-xs font-semibold tracking-wide text-neutral-500 uppercase">
            Shortcuts
          </h2>
          <div className="rounded-2xl border border-neutral-200 bg-white p-4">
            <div className="flex items-center justify-between gap-3">
              <div>
                <p className="text-sm font-medium">Open spotlight</p>
                <p className="text-xs text-neutral-500">Global shortcut</p>
              </div>
              <kbd className="rounded-md border border-neutral-300 bg-neutral-100 px-2 py-1 font-mono text-xs text-neutral-600">
                Win + Space
              </kbd>
            </div>
          </div>
        </section>

        <section className="mt-6">
          <h2 className="mb-2 text-xs font-semibold tracking-wide text-neutral-500 uppercase">
            About
          </h2>
          <div className="rounded-2xl border border-neutral-200 bg-white p-4">
            <div className="flex items-center justify-between gap-3">
              <div>
                <p className="text-sm font-medium">WinSpotlight</p>
                <p className="text-xs text-neutral-500">Version 0.1.0</p>
              </div>
              <button
                type="button"
                onClick={() => invoke("open_store")}
                className="rounded-lg border border-neutral-200 bg-white px-3 py-1.5 text-xs font-medium text-neutral-700 transition-colors hover:bg-neutral-100"
              >
                Check for updates
              </button>
            </div>
          </div>
        </section>
      </div>
    </main>
  );
}
