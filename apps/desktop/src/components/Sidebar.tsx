import {
  Bot,
  ChevronLeft,
  ChevronRight,
  FileText,
  MessageSquare,
  Plus,
  Download,
  FileJson,
  Pencil,
  Search,
  Settings,
  Trash2,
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
  conversationSearch: string;
  onPageChange: (page: Page) => void;
  onConversationSearchChange: (value: string) => void;
  onNewChat: () => void;
  onSelectChat: (id: string) => void;
  onRenameChat: (id: string) => void;
  onDeleteChat: (id: string) => void;
  onExportChat: (id: string, format: "markdown" | "json") => void;
  onToggle: () => void;
};

export function Sidebar({
  page,
  chats,
  activeChatId,
  settings,
  collapsed,
  conversationSearch,
  onPageChange,
  onConversationSearchChange,
  onNewChat,
  onSelectChat,
  onRenameChat,
  onDeleteChat,
  onExportChat,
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
        {!collapsed && (
          <label className="sidebar-search">
            <Search size={14} aria-hidden="true" />
            <span className="sr-only">{t("searchConversations")}</span>
            <input
              value={conversationSearch}
              onChange={(event) => onConversationSearchChange(event.target.value)}
              placeholder={t("searchConversations")}
              maxLength={256}
            />
          </label>
        )}
        <div className="sidebar-chat-list">
          {chats.map((chat) => (
            <div className="sidebar-chat-row" key={chat.id}>
              <button
                type="button"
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
                {!collapsed && (
                  <span className="sidebar-link-text">{chat.title}</span>
                )}
              </button>
              {!collapsed && (
                <div className="sidebar-chat-actions">
                  <button
                    type="button"
                    className="icon-button"
                    onClick={() => onRenameChat(chat.id)}
                    aria-label={`${t("renameConversation")} ${chat.title}`}
                    title={t("renameConversation")}
                  >
                    <Pencil size={13} />
                  </button>
                  <button
                    type="button"
                    className="icon-button"
                    onClick={() => onExportChat(chat.id, "markdown")}
                    aria-label={`${t("exportMarkdown")} ${chat.title}`}
                    title={t("exportMarkdown")}
                  >
                    <Download size={13} />
                  </button>
                  <button
                    type="button"
                    className="icon-button"
                    onClick={() => onExportChat(chat.id, "json")}
                    aria-label={`${t("exportJson")} ${chat.title}`}
                    title={t("exportJson")}
                  >
                    <FileJson size={13} />
                  </button>
                  <button
                    type="button"
                    className="icon-button danger-button"
                    onClick={() => onDeleteChat(chat.id)}
                    aria-label={`${t("deleteConversation")} ${chat.title}`}
                    title={t("deleteConversation")}
                  >
                    <Trash2 size={13} />
                  </button>
                </div>
              )}
            </div>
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
