import os
import sys

from ._board_extra import pointer
from ._structs import SwigPyObject

MAJOR_MINOR = "10.0"


def _user_config_path():
    if sys.platform.startswith("win"):
        return os.environ.get("APPDATA") or os.path.join(os.path.expanduser("~"), "AppData", "Roaming")
    if sys.platform == "darwin":
        return os.path.join(os.path.expanduser("~"), "Library", "Preferences")
    return os.environ.get("XDG_CONFIG_HOME") or os.path.join(os.path.expanduser("~"), ".config")


def _wrong(method, position, kind):
    return TypeError(f"in method 'SETTINGS_MANAGER_{method}', argument {position} of type '{kind}'")


def _no_arguments(method, arguments):
    if arguments:
        raise TypeError(f"SETTINGS_MANAGER.{method}() takes no arguments ({len(arguments)} given)")


def _one_text(method, arguments):
    if len(arguments) != 1:
        raise TypeError(f"SETTINGS_MANAGER.{method}() takes exactly 1 argument ({len(arguments)} given)")
    return str(arguments[0])


def _sub_path(name):
    return os.path.join(SETTINGS_MANAGER.GetUserSettingsPath(), name)


class SETTINGS_MANAGER:
    def __init__(self, *arguments):
        _no_arguments("__init__", arguments)

    def IsOK(self):
        return True

    def SettingsDirectoryValid(self):
        return True

    @staticmethod
    def GetSettingsVersion():
        return MAJOR_MINOR

    @staticmethod
    def IsSettingsPathValid(*arguments):
        path = _one_text("IsSettingsPathValid", arguments)
        return os.path.exists(os.path.join(path, "kicad_common")) or os.path.exists(os.path.join(path, "kicad_common.json"))

    def GetColorSettingsPath(self, *arguments):
        _no_arguments("GetColorSettingsPath", arguments)
        return _sub_path("colors")

    def GetToolbarSettingsPath(self, *arguments):
        _no_arguments("GetToolbarSettingsPath", arguments)
        return _sub_path("toolbars")

    def GetCommonSettings(self, *arguments):
        _no_arguments("GetCommonSettings", arguments)
        return pointer("COMMON_SETTINGS *")

    def GetColorSettingsList(self, *arguments):
        _no_arguments("GetColorSettingsList", arguments)
        return pointer("std::vector< COLOR_SETTINGS *,std::allocator< COLOR_SETTINGS * > > *")

    def GetOpenProjects(self, *arguments):
        _no_arguments("GetOpenProjects", arguments)
        return pointer("std::vector< wxString,std::allocator< wxString > > *")

    def GetMigratedColorSettings(self, *arguments):
        _no_arguments("GetMigratedColorSettings", arguments)
        return pointer("std::map< wxString,COLOR_SETTINGS *,std::less< wxString >,std::allocator< std::pair< wxString const,COLOR_SETTINGS * > > > &")

    def Prj(self, *arguments):
        _no_arguments("Prj", arguments)
        return pointer("PROJECT &")

    def AddNewColorSettings(self, *arguments):
        _one_text("AddNewColorSettings", arguments)
        return pointer("COLOR_SETTINGS *")

    def GetColorSettings(self, *arguments):
        _one_text("GetColorSettings", arguments)
        return pointer("COLOR_SETTINGS *")

    def GetProject(self, *arguments):
        _one_text("GetProject", arguments)
        return None

    def GetProjectForPath(self, *arguments):
        _one_text("GetProjectForPath", arguments)
        return None

    def IsProjectOpen(self, *arguments):
        _no_arguments("IsProjectOpen", arguments)
        return False

    def IsProjectOpenNotDummy(self, *arguments):
        _no_arguments("IsProjectOpenNotDummy", arguments)
        return False

    def ClearFileHistory(self, *arguments):
        _no_arguments("ClearFileHistory", arguments)
        return None

    def GetProjectBackupsPath(self, *arguments):
        _no_arguments("GetProjectBackupsPath", arguments)
        return "-backups"

    def GetBackupRootForProject(self, *arguments):
        return self._root_for_project("GetBackupRootForProject", "-backups", arguments)

    def GetAutosaveRootForProject(self, *arguments):
        return self._root_for_project("GetAutosaveRootForProject", "", arguments)

    @staticmethod
    def _root_for_project(method, text, arguments):
        if len(arguments) > 1 or (arguments and arguments[0] is not None):
            raise TypeError(f"SETTINGS_MANAGER.{method}() argument mismatch")
        return text

    def GetLocalHistoryDirForProject(self, *arguments):
        return self._root_for_project("GetLocalHistoryDirForProject", ".history", arguments)

    def GetLocalHistoryDirForPath(self, *arguments):
        path = _one_text("GetLocalHistoryDirForPath", arguments)
        return os.path.normpath(os.path.join(path, ".history"))

    def ResetToDefaults(self, *arguments):
        _no_arguments("ResetToDefaults", arguments)
        return None

    def Save(self, *arguments):
        if len(arguments) > 1 or (arguments and arguments[0] is not None):
            raise _wrong("Save", 2, "JSON_SETTINGS *")
        return None

    def SaveProject(self, *arguments):
        if len(arguments) > 1:
            raise TypeError("SETTINGS_MANAGER.SaveProject() takes at most 1 argument")
        return False

    def SetKiway(self, aKiway):
        if aKiway is not None:
            raise _wrong("SetKiway", 2, "KIWAY *")
        return None

    def UnloadProject(self, aProject, aSave=True):
        if aProject is not None:
            raise _wrong("UnloadProject", 2, "PROJECT *")
        return False

    def ReloadColorSettings(self, *arguments):
        _no_arguments("ReloadColorSettings", arguments)
        return None

    def GetPreviousVersionPaths(self, *arguments):
        if len(arguments) > 1:
            raise TypeError("SETTINGS_MANAGER.GetPreviousVersionPaths() takes at most 1 argument")
        return pointer("std::vector< wxString,std::allocator< wxString > >")

    def LoadProject(self, aFullPath, aSetActive=True):
        return os.path.isfile(os.path.splitext(str(aFullPath))[0] + ".kicad_pro")

    def SaveProjectAs(self, *arguments):
        raise _wrong("SaveProjectAs", 2, "wxString const &")

    def SaveProjectCopy(self, *arguments):
        raise _wrong("SaveProjectCopy", 2, "wxString const &")

    def BackupProject(self, *arguments):
        raise _wrong("BackupProject", 2, "REPORTER &")

    def TriggerBackupIfNeeded(self, *arguments):
        raise _wrong("TriggerBackupIfNeeded", 2, "REPORTER &")

    def MigrateFromPreviousVersion(self, *arguments):
        raise _wrong("MigrateFromPreviousVersion", 2, "wxString const &")

    def SaveColorSettings(self, *arguments):
        raise _wrong("SaveColorSettings", 2, "COLOR_SETTINGS *")

    def GetPathForSettingsFile(self, *arguments):
        raise _wrong("GetPathForSettingsFile", 2, "JSON_SETTINGS *")

    def FlushAndRelease(self, aSettings, aSave=True):
        if aSettings is not None:
            raise _wrong("FlushAndRelease", 2, "JSON_SETTINGS *")
        return None

    def Load(self, *arguments):
        if len(arguments) > 1 or (arguments and arguments[0] is not None):
            raise _wrong("Load", 2, "JSON_SETTINGS *")
        return None

    @staticmethod
    def GetUserSettingsPath():
        override = os.environ.get("KICAD_CONFIG_HOME")
        base = override if override else os.path.join(_user_config_path(), "kicad")
        return os.path.normpath(os.path.join(base, MAJOR_MINOR))

    def IsOK(self):
        return True

    def GetCommonSettings(self):
        return SwigPyObject("COMMON_SETTINGS *")

    def GetColorSettingsList(self):
        return SwigPyObject("std::vector< COLOR_SETTINGS *,std::allocator< COLOR_SETTINGS * > > *")

    def GetOpenProjects(self):
        return SwigPyObject("std::vector< wxString,std::allocator< wxString > > *")

    def GetColorSettings(self, aName):
        return SwigPyObject("COLOR_SETTINGS *")
