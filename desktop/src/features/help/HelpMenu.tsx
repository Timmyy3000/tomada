import { useCallback, useEffect, useState } from "react";
import { Bug, CircleQuestionMark, ExternalLink, Keyboard, MessageSquare, Play } from "lucide-react";
import { onHelpMenu, openPage } from "../../adapter/host/host";
import { IconButton } from "../../components/Button";
import { Menu, MenuItem, MenuSeparator } from "../../components/Menu";
import { Popover } from "../../components/Popover";
import { useEditor, useEditorApi } from "../../state/store";
import { openChatSetup } from "../chat-setup/store";

/** What Help offers, on Home and in the project's menu. A Mac has it in the menu bar too (src-tauri/src/mac.rs). */
export function useHelp() {
  const api = useEditorApi();
  const sample = useEditor((s) => s.openSample);
  return {
    sample: sample && (() => void sample()),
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
        <IconButton label="Help" data-popover-trigger="" aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
          <CircleQuestionMark size={18} aria-hidden />
        </IconButton>
      }
    >
      <Menu label="Help">
        {help.sample && (
          <MenuItem icon={<Play size={16} />} onClick={then(help.sample)}>
            Sample film
          </MenuItem>
        )}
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
  const { sample, chat, shortcuts } = useHelp();
  useEffect(() => onHelpMenu((what) => (what === "sample" ? sample?.() : what === "chat" ? chat() : shortcuts())));
  return null;
}
