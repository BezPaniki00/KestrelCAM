"""Rebuild small, original CAD fixtures with explicitly declared file units.

box_inch intentionally stores numeric dimensions 10 x 20 x 5 in inches;
its expected imported millimetre dimensions are 254 x 508 x 127.
"""
from pathlib import Path
from OCP.BRep import BRep_Builder
from OCP.BRepPrimAPI import BRepPrimAPI_MakeBox, BRepPrimAPI_MakeCylinder
from OCP.IFSelect import IFSelect_RetDone
from OCP.Interface import Interface_Static
from OCP.STEPControl import STEPControl_Controller, STEPControl_Writer, STEPControl_AsIs
from OCP.TopLoc import TopLoc_Location
from OCP.TopoDS import TopoDS_Compound
from OCP.gp import gp_Trsf, gp_Vec, gp_Ax1, gp_Pnt, gp_Dir
import math

root = Path(__file__).resolve().parents[1] / "openmill-core/tests/fixtures"
root.mkdir(parents=True, exist_ok=True)


def write(name, shape, unit="MM"):
    STEPControl_Controller.Init_s()
    Interface_Static.SetCVal_s("write.step.unit", unit)
    writer = STEPControl_Writer()
    writer.Model().SetLocalLengthUnit(1.0)
    assert writer.Transfer(shape, STEPControl_AsIs) == IFSelect_RetDone
    assert writer.Write(str(root / name)) == IFSelect_RetDone


write("box_mm.step", BRepPrimAPI_MakeBox(10, 20, 5).Shape())
write("box_inch.stp", BRepPrimAPI_MakeBox(10, 20, 5).Shape(), "INCH")
write("cylinder.step", BRepPrimAPI_MakeCylinder(5, 12).Shape())
builder = BRep_Builder()
compound = TopoDS_Compound()
builder.MakeCompound(compound)
builder.Add(compound, BRepPrimAPI_MakeBox(10, 20, 5).Shape())
move = gp_Trsf()
move.SetTranslation(gp_Vec(30, 0, 7))
builder.Add(compound, BRepPrimAPI_MakeBox(4, 6, 8).Shape().Moved(TopLoc_Location(move)))
write("assembly.step", compound)
turn = gp_Trsf()
turn.SetRotation(gp_Ax1(gp_Pnt(0, 0, 0), gp_Dir(1, 0, 0)), -math.pi / 2)
turn.SetTranslationPart(gp_Vec(20, 0, 20))
write("curved_surface.step", BRepPrimAPI_MakeCylinder(20, 40).Shape().Moved(TopLoc_Location(turn)))
