import type { Member } from "../types";
import { createContext, useContext, useSyncExternalStore } from "react";
import type { Bridge } from "../bridge";
import { currentAppearance, subscribeAppearance, type Appearance } from "./appearance";

export const BridgeContext = createContext<Bridge | null>(null);

export function useBridge(): Bridge {
  const bridge = useContext(BridgeContext);
  if (!bridge) throw new Error("useBridge outside BridgeContext");
  return bridge;
}

/** The group's members, for showing @mentions by name. */
export const MembersContext = createContext<Member[]>([]);

/** Opens the card for a person, next to the element that was clicked. */
export const PersonContext = createContext<(id: string, anchor: HTMLElement) => void>(() => undefined);

export function useOpenPerson() {
  return useContext(PersonContext);
}

export function useAppearance(): Appearance {
  return useSyncExternalStore(subscribeAppearance, currentAppearance);
}
