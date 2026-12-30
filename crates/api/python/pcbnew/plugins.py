import importlib
import inspect
import json
import os
import sys
import traceback
from math import ceil, floor, sqrt

from ._geometry import FromMM, FromMils
from ._settings import SETTINGS_MANAGER

KICAD_PLUGINS = {}
NOT_LOADED_WIZARDS = ""
PLUGIN_DIRECTORIES_SEARCH = ""
FULL_BACK_TRACE = ""

__all__ = [
    "KICAD_PLUGINS",
    "uMM",
    "uMils",
    "uFloat",
    "uInteger",
    "uBool",
    "uRadians",
    "uDegrees",
    "uPercent",
    "uString",
    "uNumeric",
    "uUnits",
    "PYTHON_ACTION_PLUGINS",
    "PYTHON_FOOTPRINT_WIZARD_LIST",
    "GetUnLoadableWizards",
    "GetWizardsSearchPaths",
    "GetWizardsBackTrace",
    "LoadPluginModule",
    "LoadPlugins",
    "KiCadPlugin",
    "FilePlugin",
    "FootprintWizardParameter",
    "FootprintWizardPlugin",
    "ActionPlugin",
    "SETTINGS_MANAGER",
    "ceil",
    "floor",
    "sqrt",
]

uMM = "mm"
uMils = "mils"
uFloat = "float"
uInteger = "integer"
uBool = "bool"
uRadians = "radians"
uDegrees = "degrees"
uPercent = "%"
uString = "string"

uNumeric = [uMM, uMils, uFloat, uInteger, uDegrees, uRadians, uPercent]
uUnits = [uMM, uMils, uFloat, uInteger, uBool, uDegrees, uRadians, uPercent, uString]


class PYTHON_ACTION_PLUGINS:
    registered = []

    @staticmethod
    def register_action(action):
        if action not in PYTHON_ACTION_PLUGINS.registered:
            PYTHON_ACTION_PLUGINS.registered.append(action)

    @staticmethod
    def deregister_action(action):
        if action in PYTHON_ACTION_PLUGINS.registered:
            PYTHON_ACTION_PLUGINS.registered.remove(action)


class PYTHON_FOOTPRINT_WIZARD_LIST:
    registered = []

    @staticmethod
    def register_wizard(wizard):
        if wizard not in PYTHON_FOOTPRINT_WIZARD_LIST.registered:
            PYTHON_FOOTPRINT_WIZARD_LIST.registered.append(wizard)

    @staticmethod
    def deregister_wizard(wizard):
        if wizard in PYTHON_FOOTPRINT_WIZARD_LIST.registered:
            PYTHON_FOOTPRINT_WIZARD_LIST.registered.remove(wizard)


def GetUnLoadableWizards():
    return NOT_LOADED_WIZARDS


def GetWizardsSearchPaths():
    return PLUGIN_DIRECTORIES_SEARCH


def GetWizardsBackTrace():
    return FULL_BACK_TRACE


def LoadPluginModule(Dirname, ModuleName, FileName):
    global NOT_LOADED_WIZARDS
    global FULL_BACK_TRACE
    global KICAD_PLUGINS

    try:
        module_filename = os.path.join(Dirname, FileName)
        mtime = os.path.getmtime(module_filename)
        mods_before = set(sys.modules)

        if ModuleName in KICAD_PLUGINS:
            plugin = KICAD_PLUGINS[ModuleName]

            for dependency in plugin["dependencies"]:
                if dependency in sys.modules:
                    del sys.modules[dependency]

            mods_before = set(sys.modules)

        mod = importlib.import_module(ModuleName)

        mods_after = set(sys.modules).difference(mods_before)
        dependencies = [m for m in mods_after if m.startswith(ModuleName)]

        KICAD_PLUGINS[ModuleName] = {
            "filename": module_filename,
            "modification_time": mtime,
            "ModuleName": mod,
            "dependencies": dependencies,
        }

    except:
        if ModuleName in KICAD_PLUGINS:
            del KICAD_PLUGINS[ModuleName]

        if NOT_LOADED_WIZARDS != "":
            NOT_LOADED_WIZARDS += "\n"
        NOT_LOADED_WIZARDS += module_filename
        FULL_BACK_TRACE += traceback.format_exc()


def LoadPlugins(bundlepath=None, userpath=None, thirdpartypath=None):
    importlib.invalidate_caches()

    try:
        bundlepath = bundlepath.decode("UTF-8")
        userpath = userpath.decode("UTF-8")
        thirdpartypath = thirdpartypath.decode("UTF-8")
    except AttributeError:
        pass

    config_path = SETTINGS_MANAGER.GetUserSettingsPath()
    plugin_directories = []

    if sys.platform.startswith("win32"):
        if bundlepath:
            bundlepath = bundlepath.replace("/", "\\")
        if thirdpartypath:
            thirdpartypath = thirdpartypath.replace("/", "\\")

    if bundlepath:
        plugin_directories.append(bundlepath)
        plugin_directories.append(os.path.join(bundlepath, "plugins"))

    if config_path:
        plugin_directories.append(os.path.join(config_path, "scripting"))
        plugin_directories.append(os.path.join(config_path, "scripting", "plugins"))

    if userpath:
        plugin_directories.append(userpath)
        plugin_directories.append(os.path.join(userpath, "plugins"))

    if thirdpartypath:
        plugin_directories.append(thirdpartypath)

    global PLUGIN_DIRECTORIES_SEARCH
    PLUGIN_DIRECTORIES_SEARCH = ""
    for plugins_dir in plugin_directories:
        if PLUGIN_DIRECTORIES_SEARCH != "":
            PLUGIN_DIRECTORIES_SEARCH += "\n"
        PLUGIN_DIRECTORIES_SEARCH += plugins_dir

    global FULL_BACK_TRACE
    FULL_BACK_TRACE = ""

    global NOT_LOADED_WIZARDS
    NOT_LOADED_WIZARDS = ""

    global KICAD_PLUGINS

    held = {os.path.normcase(os.path.abspath(path)) for path in json.loads(os.environ.get("KELVIN_HELD_PLUGINS", "[]"))}

    for plugins_dir in plugin_directories:
        if not os.path.isdir(plugins_dir) or os.path.normcase(os.path.abspath(plugins_dir)) in held:
            continue

        if plugins_dir not in sys.path:
            sys.path.append(plugins_dir)

        for module in os.listdir(plugins_dir):
            fullPath = os.path.join(plugins_dir, module)

            if os.path.normcase(os.path.abspath(fullPath)) in held:
                continue

            if os.path.isdir(fullPath):
                if os.path.exists(os.path.join(fullPath, "__init__.py")):
                    LoadPluginModule(plugins_dir, module, module)
                else:
                    if NOT_LOADED_WIZARDS != "":
                        NOT_LOADED_WIZARDS += "\n"
                    NOT_LOADED_WIZARDS += "Skip subdir " + fullPath
                continue

            if module == "__init__.py" or module[-3:] != ".py":
                continue

            LoadPluginModule(plugins_dir, module[:-3], module)


class KiCadPlugin:
    def __init__(self):
        pass

    def register(self):
        if isinstance(self, FilePlugin):
            pass

        if isinstance(self, FootprintWizardPlugin):
            PYTHON_FOOTPRINT_WIZARD_LIST.register_wizard(self)
            return

        if isinstance(self, ActionPlugin):
            self.__plugin_path = inspect.getfile(self.__class__)
            if self.__plugin_path.endswith(".pyc") and os.path.isfile(self.__plugin_path[:-1]):
                self.__plugin_path = self.__plugin_path[:-1]
            self.__plugin_path = self.__plugin_path + "/" + self.__class__.__name__
            PYTHON_ACTION_PLUGINS.register_action(self)
            return

        return

    def deregister(self):
        if isinstance(self, FilePlugin):
            pass

        if isinstance(self, FootprintWizardPlugin):
            PYTHON_FOOTPRINT_WIZARD_LIST.deregister_wizard(self)
            return

        if isinstance(self, ActionPlugin):
            PYTHON_ACTION_PLUGINS.deregister_action(self)
            return

        return

    def GetPluginPath(self):
        return self.__plugin_path


class FilePlugin(KiCadPlugin):
    def __init__(self):
        KiCadPlugin.__init__(self)


class FootprintWizardParameter(object):
    _true = ["true", "t", "y", "yes", "on", "1", 1]
    _false = ["false", "f", "n", "no", "off", "0", 0, "", None]

    _bools = _true + _false

    def __init__(self, page, name, units, default, **kwarg):
        self.page = page
        self.name = name
        self.hint = kwarg.get("hint", "")
        self.designator = kwarg.get("designator", " ")

        if units.lower() in uUnits:
            self.units = units.lower()
        elif units.lower() == "percent":
            self.units = uPercent
        elif type(units) in [list, tuple]:
            self.units = ",".join([str(el).strip() for el in units])
        else:
            self.units = units

        self.multiple = int(kwarg.get("multiple", 1))
        self.min_value = kwarg.get("min_value", None)
        self.max_value = kwarg.get("max_value", None)

        self.SetValue(default)
        self.default = self.raw_value

    def ClearErrors(self):
        self.error_list = []

    def AddError(self, err, info=None):
        if err in self.error_list:
            return
        if info is not None:
            err = err + " (" + str(info) + ")"

        self.error_list.append(err)

    def Check(self, min_value=None, max_value=None, multiple=None, info=None):
        if min_value is None:
            min_value = self.min_value
        if max_value is None:
            max_value = self.max_value
        if multiple is None:
            multiple = self.multiple

        if self.units not in uUnits and "," not in self.units:
            self.AddError("type '{t}' unknown".format(t=self.units), info)
            self.AddError("Allowable types: " + str(self.units), info)

        if self.units in uNumeric:
            try:
                to_num = float(self.raw_value)

                if min_value is not None:
                    if to_num < min_value:
                        self.AddError("value '{v}' is below minimum ({m})".format(v=self.raw_value, m=min_value), info)

                if max_value is not None:
                    if to_num > max_value:
                        self.AddError("value '{v}' is above maximum ({m})".format(v=self.raw_value, m=max_value), info)

            except:
                self.AddError("value '{v}' is not of type '{t}'".format(v=self.raw_value, t=self.units), info)

        if self.units == uInteger:
            try:
                to_int = int(self.raw_value)

                if multiple is not None and multiple > 1:
                    if (to_int % multiple) > 0:
                        self.AddError("value '{v}' is not a multiple of {m}".format(v=self.raw_value, m=multiple), info)
            except:
                self.AddError("value '{v}' is not an integer".format(v=self.raw_value), info)

        if self.units == uBool:
            if self.raw_value in [True, False] or str(self.raw_value).lower() in self._bools:
                pass
            else:
                self.AddError("value '{v}' is not a boolean value".format(v=self.raw_value), info)

    @property
    def value(self):
        v = str(self.raw_value)

        if self.units == uInteger:
            return int(v)
        elif self.units in uNumeric:
            v = v.replace(",", ".")
            v = float(v)

            if self.units == uMM:
                return FromMM(v)

            elif self.units == uMils:
                return FromMils(v)

            else:
                return v

        elif self.units == uBool:
            if v.lower() in self._true:
                return True
            else:
                return False
        else:
            return v

    def DefaultValue(self):
        self.raw_value = str(self.default)

    def SetValue(self, new_value):
        new_value = str(new_value)

        if len(new_value.strip()) == 0:
            if not self.units in [uString, uBool]:
                return

        if self.units == uBool:
            new_value = "1" if new_value.lower() in self._true else "0"
        elif self.units in uNumeric:
            new_value = new_value.replace(",", ".")
        elif "," in self.units:
            if new_value not in self.units.split(","):
                new_value = self.units.split(",")[0]

        self.raw_value = new_value

    def __str__(self):
        s = self.name + ": " + str(self.raw_value)

        if self.units in [uMM, uMils, uPercent, uRadians, uDegrees]:
            s += self.units
        elif self.units == uBool:
            s = self.name + ": {b}".format(b="True" if self.value else "False")
        elif self.units == uString:
            s = self.name + ": '" + self.raw_value + "'"

        return s


class FootprintWizardPlugin(KiCadPlugin, object):
    def __init__(self):
        KiCadPlugin.__init__(self)
        self.defaults()

    def defaults(self):
        self.module = None
        self.params = []

        self.name = "KiCad FP Wizard"
        self.description = "Undefined Footprint Wizard plugin"
        self.image = ""
        self.buildmessages = ""

    def AddParam(self, page, name, unit, default, **kwarg):
        if self.GetParam(page, name) is not None:
            return

        param = FootprintWizardParameter(page, name, unit, default, **kwarg)
        self.params.append(param)

    @property
    def parameters(self):
        pages = {}
        for p in self.params:
            if p.page not in pages:
                pages[p.page] = {}

            pages[p.page][p.name] = p.value

        return pages

    @property
    def values(self):
        return self.parameters

    def ResetWizard(self):
        for p in self.params:
            p.DefaultValue()

    def GetName(self):
        return self.name

    def GetImage(self):
        return self.image

    def GetDescription(self):
        return self.description

    def GetValue(self):
        raise NotImplementedError

    def GetReferencePrefix(self):
        return "REF"

    def GetParam(self, page, name):
        for p in self.params:
            if p.page == page and p.name == name:
                return p

        return None

    def CheckParam(self, page, name, **kwarg):
        self.GetParam(page, name).Check(**kwarg)

    def AnyErrors(self):
        return any([len(p.error_list) > 0 for p in self.params])

    @property
    def pages(self):
        page_list = []
        for p in self.params:
            if p.page not in page_list:
                page_list.append(p.page)

        return page_list

    def GetNumParameterPages(self):
        return len(self.pages)

    def GetParameterPageName(self, page_n):
        return self.pages[page_n]

    def GetParametersByPageName(self, page_name):
        params = []

        for p in self.params:
            if p.page == page_name:
                params.append(p)

        return params

    def GetParametersByPageIndex(self, page_index):
        return self.GetParametersByPageName(self.GetParameterPageName(page_index))

    def GetParameterDesignators(self, page_index):
        params = self.GetParametersByPageIndex(page_index)
        return [str(p.designator) for p in params]

    def GetParameterNames(self, page_index):
        params = self.GetParametersByPageIndex(page_index)
        return [p.name for p in params]

    def GetParameterValues(self, page_index):
        params = self.GetParametersByPageIndex(page_index)
        return [str(p.raw_value) for p in params]

    def GetParameterErrors(self, page_index):
        params = self.GetParametersByPageIndex(page_index)
        return [str("\n".join(p.error_list)) for p in params]

    def GetParameterTypes(self, page_index):
        params = self.GetParametersByPageIndex(page_index)
        return [str(p.units) for p in params]

    def GetParameterHints(self, page_index):
        params = self.GetParametersByPageIndex(page_index)
        return [str(p.hint) for p in params]

    def SetParameterValues(self, page_index, list_of_values):
        params = self.GetParametersByPageIndex(page_index)

        for i, param in enumerate(params):
            if i >= len(list_of_values):
                break
            param.SetValue(list_of_values[i])

    def GetFootprint(self):
        self.BuildFootprint()
        return self.module

    def BuildFootprint(self):
        return

    def GetBuildMessages(self):
        return self.buildmessages

    def Show(self):
        text = "Footprint Wizard Name:        {name}\n".format(name=self.GetName())
        text += "Footprint Wizard Description: {desc}\n".format(desc=self.GetDescription())

        n_pages = self.GetNumParameterPages()

        text += "Pages: {n}\n".format(n=n_pages)

        for i in range(n_pages):
            name = self.GetParameterPageName(i)

            params = self.GetParametersByPageName(name)

            text += "{name}\n".format(name=name)

            for j in range(len(params)):
                text += "\t{param}{err}\n".format(
                    param=str(params[j]),
                    err=" *" if len(params[j].error_list) > 0 else "",
                )

        if self.AnyErrors():
            text += " * Errors exist for these parameters"

        return text


class ActionPlugin(KiCadPlugin, object):
    def __init__(self):
        KiCadPlugin.__init__(self)
        self.icon_file_name = ""
        self.dark_icon_file_name = ""
        self.show_toolbar_button = False
        self.defaults()

    def defaults(self):
        self.name = "Undefined Action plugin"
        self.category = "Undefined"
        self.description = ""

    def GetClassName(self):
        return type(self).__name__

    def GetName(self):
        return self.name

    def GetCategoryName(self):
        return self.category

    def GetDescription(self):
        return self.description

    def GetShowToolbarButton(self):
        return self.show_toolbar_button

    def GetIconFileName(self, dark):
        if dark and self.dark_icon_file_name:
            return self.dark_icon_file_name
        else:
            return self.icon_file_name

    def Run(self):
        return
