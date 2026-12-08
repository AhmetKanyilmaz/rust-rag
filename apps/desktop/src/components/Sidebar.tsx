import {
  Bot,
  ChevronLeft,
  ChevronRight,
  FileText,
  MessageSquare,
  Plus,
  Settings,
  Wifi,
  WifiOff,
} from "lucide-react";

import { translate } from "../lib/i18n";
import type { AppSettings, Page } from "../types";

export type ChatNavigationItem = {
  id: string;
  title: string;
};

type Props = {
  page: Page;
  chats: ChatNavigationItem[];
  activeChatId: string | null;
  settings: AppSettings;
  collapsed: boolean;
  onPageChange: (page: Page) => void;
  onNewChat: () => void;
  onSelectChat: (id: string) => void;
  onToggle: () => void;
};

export function Sidebar({
  page,
  chats,
  activeChatId,
  settings,
  collapsed,
  onPageChange,
  onNewChat,
  onSelectChat,
  onToggle,
}: Props) {
  const t = (key: Parameters<typeof translate>[1]) =>
    translate(settings.locale, key);
  const pages: Array<{
    id: Page;
    label: Parameters<typeof translate>[1];
    icon: typeof FileText;
  }> = [
    { id: "documents", label: "documents", icon: FileText },
    { id: "models", label: "models", icon: Bot },
    { id: "settings", label: "settings", icon: Settings },
  ];

  return (
    <aside
      className={`sidebar ${collapsed ? "sidebar-collapsed" : ""}`}
      aria-label={t("primaryNavigation")}
    >
      <div className="sidebar-brand">
        <div className="brand-mark" aria-hidden="true">
          <Bot size={19} />
        </div>
        {!collapsed && <span className="brand-name">rust-rag</span>}
        <button
          type="button"
          className="icon-button sidebar-toggle"
          onClick={onToggle}
          aria-label={collapsed ? t("sidebarExpand") : t("sidebarCollapse")}
          title={collapsed ? t("sidebarExpand") : t("sidebarCollapse")}
        >
          {collapsed ? <ChevronRight size={17} /> : <ChevronLeft size={17} />}
        </button>
      </div>

      <button
        type="button"
        className="new-chat-button"
        onClick={onNewChat}
        title={t("newChat")}
      >
        <Plus size={17} aria-hidden="true" />
        {!collapsed && <span>{t("newChat")}</span>}
      </button>

      <div className="sidebar-section">
        {!collapsed && <p className="sidebar-section-label">{t("chats")}</p>}
        <div className="sidebar-chat-list">
          {chats.map((chat) => (
            <button
              type="button"
              key={chat.id}
              className={`sidebar-link sidebar-chat-link ${
                activeChatId === chat.id && page === "chat"
                  ? "sidebar-link-active"
                  : ""
              }`}
              onClick={() => onSelectChat(chat.id)}
              title={chat.title}
              aria-current={
                activeChatId === chat.id && page === "chat" ? "page" : undefined
              }
            >
              <MessageSquare size={16} aria-hidden="true" />
              {!collapsed && <span className="sidebar-link-text">{chat.title}</span>}
            </button>
          ))}
          {chats.length === 0 && !collapsed && (
            <p className="sidebar-empty">{t("noChats")}</p>
          )}
        </div>
      </div>

      <nav className="sidebar-nav" aria-label="Workspace">
        {pages.map(({ id, label, icon: Icon }) => (
          <button
            type="button"
            className={`sidebar-link ${page === id ? "sidebar-link-active" : ""}`}
            key={id}
            onClick={() => onPageChange(id)}
            title={t(label)}
            aria-current={page === id ? "page" : undefined}
          >
            <Icon size={17} aria-hidden="true" />
            {!collapsed && <span>{t(label)}</span>}
          </button>
        ))}
      </nav>

      <div className="sidebar-status" title={settings.offlineMode ? t("offline") : t("online")}>
        {settings.offlineMode ? (
          <WifiOff size={16} aria-hidden="true" />
        ) : (
          <Wifi size={16} aria-hidden="true" />
        )}
        {!collapsed && (
          <span>{settings.offlineMode ? t("offline") : t("remoteMode")}</span>
        )}
      </div>
    </aside>
  );
}
