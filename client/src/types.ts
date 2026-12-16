export interface GroupInfo {
  id: string;
  name: string;
  created_by: string;
}

export interface Status {
  id: string;
  name: string | null;
  group: GroupInfo | null;
  /** Holding an invite, waiting to reach the person who sent it. */
  joining: boolean;
  /** Name of a group its owner just deleted. */
  deleted_group: string | null;
}

export interface Channel {
  id: string;
  name: string;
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
}

export type NodeEvent =
  | { type: "message"; message: Message }
  | { type: "group" }
  | { type: "channels" }
  | { type: "members" };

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
