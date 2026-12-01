'use client';

import { useEffect, useRef, useState } from "react";
import { motion } from "framer-motion";
import { getCurrentWindow } from "@tauri-apps/api/window";
import Spotlight from "@/components/spotlight";

const overlayTransition = {
  duration: 0.22,
  ease: [0.16, 1, 0.3, 1] as const,
};

export default function Page() {
  const [isRevealed, setIsRevealed] = useState(false);
  const revealTimer = useRef<number | null>(null);
  const blurTimer = useRef<number | null>(null);
  const lastFocused = useRef(0);

  useEffect(() => {
    const clearTimers = () => {
      if (revealTimer.current) {
        window.clearTimeout(revealTimer.current);
        revealTimer.current = null;
      }
      if (blurTimer.current) {
        window.clearTimeout(blurTimer.current);
        blurTimer.current = null;
      }
    };

    const prepareReveal = () => {
      clearTimers();
      lastFocused.current = Date.now();
      setIsRevealed(false);

      if (document.visibilityState === "visible") {
        revealTimer.current = window.setTimeout(() => {
          setIsRevealed(true);
          revealTimer.current = null;
        }, 200);
      }
    };

    const hideContent = () => {
      clearTimers();
      // Give the window a grace period to regain focus (e.g. while typing,
      // clicking inside the panel, or transient focus shifts) before hiding.
      // If the window was focused very recently, allow a longer grace period
      // so panel collapse/expand churn doesn't fade the content out.
      const recentlyFocused = Date.now() - lastFocused.current < 2000;
      const delay = recentlyFocused ? 800 : 250;
      blurTimer.current = window.setTimeout(() => {
        if (!document.hasFocus()) {
          setIsRevealed(false);
        }
        blurTimer.current = null;
      }, delay);
    };

    prepareReveal();
    document.addEventListener("visibilitychange", prepareReveal);
    window.addEventListener("focus", prepareReveal);
    window.addEventListener("blur", hideContent);

    return () => {
      clearTimers();
      document.removeEventListener("visibilitychange", prepareReveal);
      window.removeEventListener("focus", prepareReveal);
      window.removeEventListener("blur", hideContent);
    };
  }, []);

  return (
    <motion.div
      initial={{ opacity: 0 }}
      animate={{ opacity: isRevealed ? 1 : 0 }}
      exit={{ opacity: 0 }}
      transition={{ duration: 0.12, ease: "easeOut" }}
      className="flex h-screen w-full items-center justify-center px-2"
      onClick={(event) => {
        if (event.target === event.currentTarget) {
          getCurrentWindow().hide().catch(console.error);
        }
      }}
    >
      <motion.div
        initial={false}
        animate={{
          y: isRevealed ? 0 : 10,
          scale: isRevealed ? 1 : 0.965,
          filter: isRevealed ? "blur(0px)" : "blur(8px)",
        }}
        transition={overlayTransition}
      >
        <Spotlight isRevealed={isRevealed} />
      </motion.div>
    </motion.div>
  );
}