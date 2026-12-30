# Port of KiCad 10.0.8 pcbnew/python/plugins/FootprintWizardBase.py.
#
# This program source code file is part of KiCad, a free EDA CAD application.
#
# Copyright (C) 2021 KiCad Developers, see AUTHORS.txt for contributors.
#
#  This program is free software; you can redistribute it and/or modify
#  it under the terms of the GNU General Public License as published by
#  the Free Software Foundation; either version 2 of the License, or
#  (at your option) any later version.
#
#  This program is distributed in the hope that it will be useful,
#  but WITHOUT ANY WARRANTY; without even the implied warranty of
#  MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
#  GNU General Public License for more details.
#
#  You should have received a copy of the GNU General Public License
#  along with this program; if not, write to the Free Software
#  Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston,
#  MA 02110-1301, USA.
#

import pcbnew


class FootprintWizard(pcbnew.FootprintWizardPlugin):
    uMM = pcbnew.uMM
    uMils = pcbnew.uMils
    uFloat = pcbnew.uFloat
    uInteger = pcbnew.uInteger
    uBool = pcbnew.uBool
    uRadians = pcbnew.uRadians
    uDegrees = pcbnew.uDegrees
    uPercent = pcbnew.uPercent
    uString = pcbnew.uString

    def __init__(self):
        super().__init__()
        self.GenerateParameterList()

    def GetName(self):
        raise NotImplementedError

    def GetDescription(self):
        raise NotImplementedError

    def GenerateParameterList(self):
        raise NotImplementedError

    def CheckParameters(self):
        raise NotImplementedError

    def BuildThisFootprint(self):
        raise NotImplementedError

    def BuildFootprint(self):
        self.buildmessages = ""
        self.module = pcbnew.FOOTPRINT(None)
        for param in self.params:
            param.ClearErrors()
            param.Check()
        self.CheckParameters()
        if self.AnyErrors():
            self.buildmessages = "Cannot build footprint: Parameters have errors:\n"
            for param in self.params:
                if param.error_list:
                    self.buildmessages += f"['{param.page}']['{param.name}']:\n"
                    self.buildmessages += "".join(f"\t{problem}\n" for problem in param.error_list)
            return
        self.buildmessages = f"Building new {self.name} footprint with the following parameters:\n" + self.Show()
        self.draw = FootprintWizardDrawingAids(self.module)
        self.module.SetValue(self.GetValue())
        self.module.SetReference(self.GetReferencePrefix() + "**")
        self.module.SetFPID(pcbnew.LIB_ID("", self.module.GetValue()))
        self.SetModule3DModel()
        thickness = self.GetTextThickness()
        self.module.Reference().SetTextThickness(thickness)
        self.module.Value().SetTextThickness(thickness)
        self.BuildThisFootprint()

    def SetModule3DModel(self):
        pass

    def GetTextSize(self):
        return pcbnew.FromMM(1.0)

    def GetTextThickness(self):
        return pcbnew.FromMM(0.15)


class FootprintWizardDrawingAids:
    defaultLineThickness = pcbnew.FromMM(0.15)
    xfrmIDENTITY = [1, 0, 0, 0, 1, 0]

    def __init__(self, module):
        self.module = module
        self.dc = {"layer": self.DefaultGraphicLayer(), "lineThickness": self.defaultLineThickness,
                   "transforms": [], "transform": self.xfrmIDENTITY}

    def DefaultGraphicLayer(self):
        return pcbnew.F_SilkS

    def DefaultTextValueLayer(self):
        return pcbnew.F_Fab

    def TransformPoint(self, x, y, mat=None):
        a, b, dx, c, d, dy = self.dc["transform"] if mat is None else mat
        return pcbnew.VECTOR2I(int(a * x + b * y + dx), int(c * x + d * y + dy))

    def SetLineThickness(self, lineThickness):
        self.dc["lineThickness"] = lineThickness

    def GetLineThickness(self):
        return self.dc["lineThickness"]

    def Reference(self, x, y, size, orientation_degree=0):
        reference = self.module.Reference()
        reference.SetPosition(self.TransformPoint(x, y))
        reference.SetTextSize(pcbnew.VECTOR2I(size, size))
        reference.SetTextAngle(pcbnew.EDA_ANGLE(orientation_degree, pcbnew.DEGREES_T))

    def Value(self, x, y, size, orientation_degree=0):
        value = self.module.Value()
        value.SetPosition(self.TransformPoint(x, y))
        value.SetTextSize(pcbnew.VECTOR2I(size, size))
        value.SetLayer(self.DefaultTextValueLayer())
        value.SetTextAngle(pcbnew.EDA_ANGLE(orientation_degree, pcbnew.DEGREES_T))
