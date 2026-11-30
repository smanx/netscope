import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";

/** Shows a real Windows executable icon (base64 PNG), falling back to an initial. */
export default function ProcIcon({ name, path }: { name: string; path: string }) {
  const [icon, setIcon] = useState<string | null>(null);

  useEffect(() => {
    if (!path) return;
    let active = true;
    invoke<string | null>("get_process_icon", { path })
      .then((data) => { if (active) setIcon(data); })
      .catch(() => {});
    return () => { active = false; };
  }, [path]);

  if (icon) {
    return <img className="proc-icon-img" src={icon} alt="" />;
  }
  return <span className="proc-icon">{name.slice(0, 1).toUpperCase()}</span>;
}
