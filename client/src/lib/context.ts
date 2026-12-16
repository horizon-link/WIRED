import { createContext, useContext, useSyncExternalStore } from "react";
import type { Bridge } from "../bridge";
import { currentAppearance, subscribeAppearance, type Appearance } from "./appearance";

export const BridgeContext = createContext<Bridge | null>(null);

export function useBridge(): Bridge {
  const bridge = useContext(BridgeContext);
  if (!bridge) throw new Error("useBridge outside BridgeContext");
  return bridge;
}

export function useAppearance(): Appearance {
  return useSyncExternalStore(subscribeAppearance, currentAppearance);
}
