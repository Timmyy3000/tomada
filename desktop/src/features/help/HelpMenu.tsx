import { useCallback, useEffect, useState } from "react";
import { Bug, CircleQuestionMark, ExternalLink, Keyboard, MessageSquare } from "lucide-react";
import { onHelpMenu, openPage } from "../../adapter/host/host";
import { Button } from "../../components/Button";
import { Menu, MenuItem, MenuSeparator } from "../../components/Menu";
import { Popover } from "../../components/Popover";
import { useEditorApi } from "../../state/store";
import { openChatSetup } from "../chat-setup/store";
import styles from "./HelpMenu.module.css";

/** What Help offers, on Home and in the project's menu. A Mac has it in the menu bar too (src-tauri/src/mac.rs). */
export function useHelp() {
  const api = useEditorApi();
  return {
    chat: () => openChatSetup(),
    shortcuts: () => api.getState().openShortcuts(),
    report: () =>
      void openPage("report").catch((e: Error) => {
        const s = api.getState();
        if (s.screen === "home") api.setState({ homeError: e.message });
        else s.notify(e.message);
      }),
  };
}

export function HelpMenu() {
  const [open, setOpen] = useState(false);
  const help = useHelp();
  const close = useCallback(() => setOpen(false), []);
  const then = (run: () => void) => () => {
    close();
    run();
  };
  return (
    <Popover
      open={open}
      onClose={close}
      label="Help"
      align="end"
      placement="below"
      trigger={
        <Button variant="quiet" className={styles.help} aria-label="Help" title="Help" data-popover-trigger="" aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
          <CircleQuestionMark size={18} aria-hidden />
          <span>Help</span>
        </Button>
      }
    >
      <Menu label="Help">
        <MenuItem icon={<MessageSquare size={16} />} onClick={then(help.chat)}>
          Set up the chat
        </MenuItem>
        <MenuSeparator />
        <MenuItem icon={<Keyboard size={16} />} onClick={then(help.shortcuts)}>
          Keyboard shortcuts
        </MenuItem>
        <MenuItem icon={<Bug size={16} />} detail={<ExternalLink size={13} aria-hidden />} onClick={then(help.report)}>
          Report a problem
        </MenuItem>
      </Menu>
    </Popover>
  );
}

/** The Mac's own Help menu, wherever the person is. */
export function HelpFromMenuBar() {
  const { chat, shortcuts } = useHelp();
  useEffect(() => onHelpMenu((what) => (what === "chat" ? chat() : shortcuts())));
  return null;
}
