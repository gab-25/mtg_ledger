import { useCallback, useEffect, useRef, useState } from "react";

const UNAVAILABLE = "Camera not available (HTTPS and permission are required). Use Search.";
/** The webcam chosen last (start dialog or camera screen), remembered per browser. */
const KEY = "scanCamera";

export type CameraDevice = { id: string; label: string };

function stored() {
  try {
    return localStorage.getItem(KEY);
  } catch {
    return null;
  }
}

/** A camera streamed into a <video>: the webcam chosen last, else the computer's default one. `devices` lists the
 *  cameras once the first one is open (their labels need the permission); `select(id)` moves to one and remembers it. */
export function useCamera() {
  const videoRef = useRef<HTMLVideoElement | null>(null);
  const [ready, setReady] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [devices, setDevices] = useState<CameraDevice[]>([]);
  const [deviceId, setDeviceId] = useState<string | null>(stored);
  /** The camera actually streaming (the browser's choice when none was asked). */
  const [current, setCurrent] = useState<string | null>(null);

  useEffect(() => {
    let stream: MediaStream | null = null;
    let cancelled = false;
    if (!navigator.mediaDevices?.getUserMedia) {
      setError(UNAVAILABLE);
      return;
    }
    setReady(false);
    setError(null);
    const video: MediaTrackConstraints = deviceId
      ? { deviceId: { exact: deviceId }, width: { ideal: 1920 } }
      : { width: { ideal: 1920 } };
    navigator.mediaDevices
      .getUserMedia({ video, audio: false })
      .then(async (s) => {
        if (cancelled) return s.getTracks().forEach((t) => t.stop());
        stream = s;
        keepFocusing(s);
        const el = videoRef.current;
        if (el) {
          el.srcObject = s;
          el.onloadedmetadata = () => setReady(true);
        }
        setCurrent(s.getVideoTracks()[0]?.getSettings?.().deviceId ?? deviceId);
        // The labels and ids are only listed once the permission is given, so after the first stream.
        const all = (await navigator.mediaDevices.enumerateDevices?.()) ?? [];
        if (cancelled) return;
        setDevices(
          all
            .filter((d) => d.kind === "videoinput" && d.deviceId)
            .map((d, i) => ({ id: d.deviceId, label: d.label || `Camera ${i + 1}` })),
        );
      })
      .catch(() => {
        if (cancelled) return;
        // The remembered camera is gone (unplugged): fall back to the default one.
        if (deviceId) {
          try {
            localStorage.removeItem(KEY);
          } catch {
            /* private mode */
          }
          setDeviceId(null);
        } else setError(UNAVAILABLE);
      });
    return () => {
      cancelled = true;
      stream?.getTracks().forEach((t) => t.stop());
    };
  }, [deviceId]);

  const select = useCallback((id: string) => {
    try {
      localStorage.setItem(KEY, id);
    } catch {
      /* private mode */
    }
    setDeviceId(id);
  }, []);

  return { videoRef, ready, error, devices, current, select };
}

/** Ask for continuous autofocus where supported (some webcams); a card held close otherwise often stays blurred. */
function keepFocusing(stream: MediaStream) {
  const track = stream.getVideoTracks()[0];
  const modes = (track?.getCapabilities?.() as { focusMode?: string[] } | undefined)?.focusMode;
  if (!modes?.includes("continuous")) return;
  track.applyConstraints({ advanced: [{ focusMode: "continuous" } as MediaTrackConstraintSet] }).catch(() => {});
}
