import json
import os
import sys
import traceback

from . import _offline

OPTIONS = ("--bundle", "--user", "--thirdparty", "--grid-nm")


def _parse(arguments):
    options = {}
    rest = []
    iterator = iter(arguments)
    for argument in iterator:
        if argument in OPTIONS:
            options[argument[2:]] = next(iterator, "")
        else:
            rest.append(argument)
    return options, rest


def _block_startup_dialogs():
    import wx
    from . import plugins

    class Loading(wx.ModalDialogHook):
        def Enter(self, dialog):
            plugins.FULL_BACK_TRACE += f"Plugin requested a dialog during discovery: {dialog.GetTitle()}\n"
            return wx.ID_CANCEL

    return Loading()


def _registered(options, application):
    from . import _footprint_wizard, plugins
    from ._zone_settings import ZONE_SETTINGS

    sys.modules.setdefault("FootprintWizardBase", _footprint_wizard)
    ZONE_SETTINGS.SMOOTHING_FILLET = ZONE_SETTINGS.CORNER_SMOOTHING_FILLET
    hook = _block_startup_dialogs() if application is not None else None
    if hook is not None:
        hook.Register()
    try:
        plugins.LoadPlugins(options.get("bundle") or None, options.get("user") or None, options.get("thirdparty") or None)
    finally:
        if hook is not None:
            hook.Unregister()
    return plugins.PYTHON_ACTION_PLUGINS.registered


def _entry(index, plugin):
    return {
        "index": index,
        "name": plugin.GetName(),
        "category": plugin.GetCategoryName(),
        "class_name": plugin.GetClassName(),
        "description": plugin.GetDescription(),
        "show_toolbar_button": bool(plugin.show_toolbar_button),
        "icon": plugin.icon_file_name,
        "path": plugin.GetPluginPath(),
    }


def list_plugins(options):
    from . import plugins

    application = _wx_application()
    entries = []
    for index, plugin in enumerate(_registered(options, application)):
        try:
            entries.append(_entry(index, plugin))
        except Exception:
            traceback.print_exc(file=sys.stderr)
    print(json.dumps({"trace": plugins.GetWizardsBackTrace()}))
    print(json.dumps(entries))
    return 0


def _wx_application():
    try:
        import wx
    except ImportError:
        return None
    if not wx.App.IsDisplayAvailable():
        return None
    return wx.GetApp() or wx.App(False)


def _board_controls(step_nm):
    import pcbnew
    import wx

    frame = wx.Frame(None)
    grid = wx.Choice(frame, pcbnew.ID_ON_GRID_SELECT, choices=[f"{int(step_nm) / 1_000_000:.6f} mm"])
    grid.SetSelection(0)
    return frame


def _keep_windows_open(application):
    import wx

    if any(window.IsShown() for window in wx.GetTopLevelWindows()):
        application.MainLoop()


def run_plugin(options, rest):
    import pcbnew

    index = int(rest[0])
    path = rest[1] if len(rest) == 2 else None
    application = _wx_application()
    plugins = _registered(options, application)
    if expected := os.environ.get("KELVIN_ACTION_PLUGIN"):
        identity = json.loads(expected)
        matches = []
        for i, candidate in enumerate(plugins):
            try:
                if [candidate.GetPluginPath(), candidate.GetClassName(), candidate.GetName()] == identity:
                    matches.append(i)
            except Exception:
                traceback.print_exc(file=sys.stderr)
        if len(matches) != 1:
            print("The plugin list changed. Reload plugins and try again.", file=sys.stderr)
            return 2
        index = matches[0]
    if not 0 <= index < len(plugins):
        print(f"no plugin with index {index}", file=sys.stderr)
        return 2
    board = pcbnew.LoadBoard(path) if path else pcbnew.GetBoard()
    plugin = plugins[index]
    controls = _board_controls(options["grid-nm"]) if application is not None and options.get("grid-nm") else None
    try:
        plugin.Run()
    except Exception:
        traceback.print_exc(file=sys.stderr)
        return 1
    finally:
        if controls is not None:
            controls.Destroy()
    if path:
        pcbnew.SaveBoard(path, board, True)
    else:
        board._flush()
        board._push_selection()
    print("KELVIN-PLUGIN-RETURNED", file=sys.stderr, flush=True)
    if application is not None:
        _keep_windows_open(application)
        if path:
            pcbnew.SaveBoard(path, board, True)
    return 0


def main(argv):
    _offline.guard()
    options, rest = _parse(argv[1:])
    if not rest:
        print("usage: python -m pcbnew._runner list|run [--bundle DIR] [--user DIR] [--thirdparty DIR] [--grid-nm STEP] INDEX [BOARD]", file=sys.stderr)
        return 2
    if rest[0] == "list":
        return list_plugins(options)
    if rest[0] == "run" and len(rest) in (2, 3):
        return run_plugin(options, rest[1:])
    print(f"unknown command {rest[0]}", file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv))
