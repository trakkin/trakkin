"use client";

import { useSidebar } from "fumadocs-ui/layouts/docs/slots/sidebar";
import { type ReactNode, useLayoutEffect, useState } from "react";
import { createPortal } from "react-dom";

export function SidebarPanel({ children }: { children: ReactNode }) {
  const { mode, collapsed } = useSidebar();
  const [panel, setPanel] = useState<HTMLElement | null>(null);

  useLayoutEffect(() => {
    setPanel(mode === "full" && collapsed ? document.querySelector<HTMLElement>("[data-sidebar-panel]") : null);
  }, [mode, collapsed]);

  return panel && createPortal(children, panel);
}
