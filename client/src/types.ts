export interface GroupInfo {
  id: string;
  name: string;
  created_by: string;
  /** Anonymity mode's current session, while it's on. */
  anonymous?: string | null;
}

export interface Status {
  id: string;
  name: string | null;
  group: GroupInfo | null;
  /** Holding an invite, waiting to reach the person who sent it. */
  joining: boolean;
  /** Name of a group its owner just deleted. */
  deleted_group: string | null;
  /** The name of a group you were just removed from. */
  removed_from: string | null;
}

export interface Channel {
  id: string;
  name: string;
  /** A voice channel: you talk in it instead of typing. */
  voice?: boolean;
}

export interface Author {
  id: string;
  name: string;
}

export interface Message {
  id: string;
  channel: string;
  author: Author;
  text: string;
  /** When it was written, unix ms (the writer's clock). */
  ts: number;
  /** When this computer got it, unix ms. */
  received_at: number;
  /** Arrived well after it was written, e.g. while you were offline. */
  late: boolean;
  mine: boolean;
  /** Lines the app prints itself (command output). Never sent. */
  system?: boolean;
  files: FileView[];
  /** The messages this one replies to. */
  replies?: ReplyView[];
  /** Keys of the members mentioned with @name. */
  mentions?: string[];
  mentions_me?: boolean;
  /** When its author last changed it, unix ms. */
  edited?: number | null;
  pinned?: boolean;
  /** The anonymity mode session it was sent in. It's erased with it. */
  session?: string | null;
}

/** A message being replied to, as a short quote. */
export interface ReplyView {
  id: string;
  /** Null when the original isn't here (deleted, or not arrived yet). */
  author: Author | null;
  text: string;
  files: number;
}

/** A message can reply to this many others at once. */
export const MAX_REPLIES = 5;

export type FileState = "ready" | "downloading" | "waiting" | "remote";

export interface FileView {
  hash: string;
  name: string;
  size: number;
  mime: string;
  state: FileState;
  /** Bytes downloaded so far. */
  have: number;
  /** A program or script: only offer to save it. */
  risky: boolean;
  /** From anonymity mode: it stays in memory, and only saving puts it on disk. */
  in_memory?: boolean;
  /** Set by the app when a download failed. */
  error?: string | null;
}

/** Which files download by themselves: up to 10 MB, only pictures up to that, or none. */
export type AutoDownload = "small" | "pictures" | "nothing";

export interface FileSettings {
  auto: AutoDownload;
  /** The most downloads may take up, in bytes. Null: no limit. */
  limit: number | null;
}

/** Space used in WIRED's folder, in bytes. */
export interface Storage {
  downloads: number;
  sent: number;
}

export interface LinkPreview {
  url: string;
  site: string;
  title: string | null;
  description: string | null;
  image: string | null;
  /** A video page, like YouTube: the picture gets a play mark. */
  video: boolean;
}

/** What a search came up with, newest first. */
export interface Found {
  messages: Message[];
  /** There were more than fit. */
  more: boolean;
}

export interface MessagePage {
  messages: Message[];
  has_more: boolean;
  first_unread: string | null;
}

export interface Member {
  id: string;
  name: string;
  online: boolean;
  me: boolean;
  /** Owns the group. */
  creator: boolean;
  /** Can manage channels. */
  admin: boolean;
  /** When they joined the group (ms). */
  joined: number | null;
  /** Hash of their profile picture, once it's on this computer. */
  avatar?: string | null;
}

export type NodeEvent =
  | { type: "message"; message: Message }
  | { type: "changed"; message: Message }
  | { type: "removed"; channel: string; id: string }
  | { type: "session_erased"; session: string }
  | { type: "file"; hash: string; state: FileState; have: number; size: number; error: string | null }
  | { type: "group" }
  | { type: "channels" }
  | { type: "members" }
  | { type: "voice" }
  | { type: "typing"; channel: string; member: string };

export interface VoiceMember {
  id: string;
  name: string;
  /** The voice channel they're in. */
  channel: string;
  muted: boolean;
  deafened: boolean;
  me: boolean;
  /** The app whose sound they share, if any. */
  sharing?: string | null;
  /** Their shared screen, if any. */
  screen?: { sound: boolean } | null;
}

/** What can be shared, when WIRED asks that itself instead of the system. */
export interface ScreenOptions {
  /** The system shows its own dialog, after you start. */
  system_asks: boolean;
  screens: { id: string; name: string }[];
  windows: { id: string; name: string }[];
}

export type ScreenPick = "any_screen" | "any_window" | { screen: string } | { window: string };
export type ScreenSound = "all" | "none" | { app: string };

export interface ScreenQuality {
  height: number;
  fps: number;
}

/** How your own share goes. */
export interface ScreenStatus {
  viewers: number;
  /** Who compresses the video, once someone watches. */
  by: "GPU" | "CPU" | null;
  width: number;
  height: number;
  /** At most. The processor stops at 30. */
  fps: number;
}

/** What a shared screen's volume and mute are saved under. */
export const screenId = (member: string) => `screen:${member}`;

/** An app that's playing something and can be shared in a call. */
export interface SoundApp {
  id: string;
  name: string;
}

/** What a shared app's volume and mute are saved under, next to the person's own. */
export const sharedId = (member: string) => `shared:${member}`;
/** A shared app starts quieter, so people can still talk over it. */
export const SHARED_VOLUME = 0.5;

export interface VoiceState {
  /** The voice channel you're in, if any. */
  channel: string | null;
  muted: boolean;
  deafened: boolean;
  /** Everyone in any voice channel, you included. */
  members: VoiceMember[];
}

/** About 10 times a second while the voice engine runs. */
export interface VoiceLevels {
  /** Your microphone, in dB (−100 is silence, 0 the loudest). */
  mic_db: number;
  talking: boolean;
  /** The level that counts as talking, in dB (set by you, or automatic). */
  threshold_db: number;
  /** The background level measured between words, in dB. */
  floor_db: number;
  /** How much of the mic is speech over noise, in dB (when the speech check or Strong is on). */
  speech_db: number | null;
  /** Ids of the others talking right now. */
  speaking: string[];
  /** Why there's no sound, if something's wrong with the devices. */
  problem: string | null;
}

export interface VoiceCleanup {
  echo: boolean;
  noise: boolean;
  /** Noise suppression with DeepFilterNet instead of WebRTC. */
  strong: boolean;
  auto_volume: boolean;
}

export interface VoiceSettings {
  /** Device names; null means the computer's default. */
  input: string | null;
  output: string | null;
  cleanup: VoiceCleanup;
  /** Only send when it sounds like a voice. */
  speech_check: boolean;
  /** How loud counts as talking, in dB. Null: decided automatically. */
  sensitivity: number | null;
  /** Per-person volume (1 = normal, up to 2). */
  volumes: Record<string, number>;
  /** People muted for you only. */
  muted_people: string[];
}

export interface VoiceSettingsView extends VoiceSettings {
  /** False when this copy was built without echo cancellation. */
  echo_available: boolean;
}

export interface DeviceList {
  inputs: string[];
  outputs: string[];
  default_input: string | null;
  default_output: string | null;
}

export interface AppInfo {
  version: string;
  /** Whether this copy can install updates by itself. */
  can_update: boolean;
  reason: string | null;
  /** The latest update check this run, if one has finished. */
  last_check: UpdateInfo | null;
}

export interface UpdateInfo {
  current: string;
  latest: string | null;
  available: boolean;
  notes: string | null;
  date: string | null;
  can_install: boolean;
  reason: string | null;
}
