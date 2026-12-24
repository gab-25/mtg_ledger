import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { cn } from "@/lib/utils";
import type { CameraDevice } from "../camera/useCamera";

type Props = { id?: string; devices: CameraDevice[]; current: string | null; onSelect: (id: string) => void; className?: string };

/** The webcam to scan with, among the computer's cameras (useCamera's devices). */
export default function CameraSelect({ id, devices, current, onSelect, className }: Props) {
  return (
    <Select value={current ?? ""} onValueChange={onSelect} disabled={devices.length < 2}>
      <SelectTrigger id={id} aria-label={id ? undefined : "Camera"} className={cn("w-auto max-w-[260px]", className)}>
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true">
          <rect x="3" y="7" width="13" height="10" rx="2" />
          <path d="M16 11l5-3v8l-5-3" />
        </svg>
        <SelectValue placeholder="Default camera" />
      </SelectTrigger>
      <SelectContent>
        {devices.map((d) => (
          <SelectItem key={d.id} value={d.id}>{d.label}</SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}
