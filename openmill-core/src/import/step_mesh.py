"""Embedded STEP -> binary STL adapter. Run by step.rs in an isolated process.

Requires cadquery-ocp==7.8.1.1.post1. All geometry is transferred in millimetres.
No input is evaluated as Python. Paths and tolerances are separate argv values.
"""
import json
import math
import struct
import sys


def limit_memory(size):
    """Constrain the isolated mesher before loading Open CASCADE."""
    if sys.platform.startswith("linux"):
        import resource
        soft, hard = resource.getrlimit(resource.RLIMIT_AS)
        cap = min(v for v in (size, soft, hard) if v != resource.RLIM_INFINITY)
        resource.setrlimit(resource.RLIMIT_AS, (cap, hard))
        return
    if sys.platform != "win32":
        return

    import ctypes as c
    from ctypes.wintypes import BOOL, DWORD, HANDLE, LPCWSTR

    class BasicLimits(c.Structure):
        _fields_ = [
            ("process_time", c.c_int64), ("job_time", c.c_int64),
            ("flags", DWORD), ("min_ws", c.c_size_t), ("max_ws", c.c_size_t),
            ("processes", DWORD), ("affinity", c.c_size_t),
            ("priority", DWORD), ("scheduling", DWORD),
        ]

    class ExtendedLimits(c.Structure):
        _fields_ = [
            ("basic", BasicLimits), ("io_counters", c.c_uint64 * 6),
            ("process_memory", c.c_size_t), ("job_memory", c.c_size_t),
            ("peak_process", c.c_size_t), ("peak_job", c.c_size_t),
        ]

    api = c.WinDLL("kernel32", use_last_error=True)
    api.CreateJobObjectW.argtypes = [c.c_void_p, LPCWSTR]
    api.CreateJobObjectW.restype = HANDLE
    api.SetInformationJobObject.argtypes = [HANDLE, c.c_int, c.c_void_p, DWORD]
    api.SetInformationJobObject.restype = BOOL
    api.AssignProcessToJobObject.argtypes = [HANDLE, HANDLE]
    api.AssignProcessToJobObject.restype = BOOL
    api.GetCurrentProcess.restype = HANDLE
    api.CloseHandle.argtypes = [HANDLE]
    job = api.CreateJobObjectW(None, None)
    if not job:
        raise c.WinError(c.get_last_error())
    try:
        limits = ExtendedLimits()
        limits.basic.flags = 0x100  # JOB_OBJECT_LIMIT_PROCESS_MEMORY
        limits.process_memory = size
        if not api.SetInformationJobObject(job, 9, c.byref(limits), c.sizeof(limits)):
            raise c.WinError(c.get_last_error())
        if not api.AssignProcessToJobObject(job, api.GetCurrentProcess()):
            raise c.WinError(c.get_last_error())
    finally:
        # Windows keeps the job alive until its last associated process exits.
        api.CloseHandle(job)


def _xcaf_load(source):
    """Attempt XCAF load to recover solid/face names and RGB colors.
    Returns (shape, solid_meta, face_color_fn) or None on fallback.
    """
    from OCP.BRep import BRep_Builder
    from OCP.IFSelect import IFSelect_RetDone
    from OCP.Quantity import Quantity_Color, Quantity_TOC_sRGB
    from OCP.STEPCAFControl import STEPCAFControl_Reader
    from OCP.TCollection import TCollection_ExtendedString
    from OCP.TDataStd import TDataStd_Name
    from OCP.TDF import TDF_Label, TDF_LabelSequence
    from OCP.TDocStd import TDocStd_Document
    from OCP.TopAbs import TopAbs_SOLID
    from OCP.TopExp import TopExp_Explorer
    from OCP.TopLoc import TopLoc_Location
    from OCP.TopoDS import TopoDS_Compound
    from OCP.XCAFDoc import (
        XCAFDoc_ColorCurv,
        XCAFDoc_ColorGen,
        XCAFDoc_ColorSurf,
        XCAFDoc_DocumentTool,
    )

    doc = TDocStd_Document(TCollection_ExtendedString("MDTV-XCAF"))
    caf = STEPCAFControl_Reader()
    caf.SetNameMode(True)
    caf.SetColorMode(True)
    caf.SetLayerMode(True)
    if caf.ReadFile(source) != IFSelect_RetDone:
        return None
    caf.ChangeReader().SetSystemLengthUnit(1.0)
    if not caf.Transfer(doc):
        return None

    st = XCAFDoc_DocumentTool.ShapeTool_s(doc.Main())
    ct = XCAFDoc_DocumentTool.ColorTool_s(doc.Main())
    roots = TDF_LabelSequence()
    st.GetFreeShapes(roots)
    if roots.Length() == 0:
        return None

    def label_name(lbl):
        if lbl.IsNull():
            return None
        attr = TDataStd_Name()
        if lbl.FindAttribute(TDataStd_Name.GetID_s(), attr):
            text = attr.Get().ToExtString().strip()
            return text if text else None
        return None

    def shape_color(sh):
        if sh.IsNull():
            return None
        qc = Quantity_Color()
        for kind in (XCAFDoc_ColorSurf, XCAFDoc_ColorGen, XCAFDoc_ColorCurv):
            if ct.GetColor(sh, kind, qc):
                # Color32 expects display sRGB, not linear OCCT components.
                return [max(0, min(255, round(v * 255))) for v in qc.Values(Quantity_TOC_sRGB)]
        if not sh.Location().IsIdentity():
            unlocated = sh.Located(TopLoc_Location())
            for kind in (XCAFDoc_ColorSurf, XCAFDoc_ColorGen, XCAFDoc_ColorCurv):
                if ct.GetColor(unlocated, kind, qc):
                    return [max(0, min(255, round(v * 255))) for v in qc.Values(Quantity_TOC_sRGB)]
        return None

    # Record (name, color) keyed by TopoDS_Shape hash/IsSame lookup list.
    solid_entries = []

    def walk(lbl, loc, parent_name, parent_color):
        if lbl.IsNull():
            return
        local_name = label_name(lbl)
        local_sh = st.GetShape_s(lbl)
        local_col = shape_color(local_sh) or parent_color
        if st.IsReference_s(lbl):
            ref_loc = loc.Multiplied(st.GetLocation_s(lbl))
            target = TDF_Label()
            if st.GetReferredShape_s(lbl, target) and not target.IsNull():
                ref_name = label_name(target)
                chosen_name = ref_name if (ref_name and (not local_name or local_name.isdigit())) else (local_name or parent_name)
                walk(target, ref_loc, chosen_name, local_col)
            return
        if st.IsAssembly_s(lbl):
            comps = TDF_LabelSequence()
            st.GetComponents_s(lbl, comps)
            name = local_name or parent_name
            for i in range(1, comps.Length() + 1):
                walk(comps.Value(i), loc, name, local_col)
            return
        if local_sh.IsNull():
            return
        located = local_sh.Moved(loc)
        name = local_name or parent_name
        exp = TopExp_Explorer(located, TopAbs_SOLID)
        while exp.More():
            s = exp.Current()
            col = shape_color(s) or local_col
            solid_entries.append((s, name, col))
            exp.Next()

    builder = BRep_Builder()
    compound = TopoDS_Compound()
    builder.MakeCompound(compound)
    for i in range(1, roots.Length() + 1):
        root = roots.Value(i)
        rshape = st.GetShape_s(root)
        if not rshape.IsNull():
            builder.Add(compound, rshape)
            walk(root, TopLoc_Location(), None, None)

    def lookup_solid_meta(solid_shape):
        for s, name, col in solid_entries:
            if s.IsSame(solid_shape):
                return name, col
        return None, None

    # Keep `doc`, `caf`, `st`, and `ct` alive while callers read colors via `shape_color`.
    return compound, lookup_solid_meta, shape_color, (doc, caf, st, ct)


def convert(source, destination, linear, angular, max_triangles, heal=False):
    from OCP.BRep import BRep_Tool
    from OCP.BRepAdaptor import BRepAdaptor_Surface
    from OCP.BRepGProp import BRepGProp
    from OCP.BRepMesh import BRepMesh_IncrementalMesh
    from OCP.GProp import GProp_GProps
    from OCP.IFSelect import IFSelect_RetDone
    from OCP.STEPControl import STEPControl_Reader
    from OCP.TopAbs import TopAbs_FACE, TopAbs_REVERSED, TopAbs_SOLID
    from OCP.TopExp import TopExp, TopExp_Explorer
    from OCP.TopTools import TopTools_IndexedMapOfShape, TopTools_IndexedDataMapOfShapeListOfShape
    from OCP.TopLoc import TopLoc_Location
    from OCP.TopoDS import TopoDS

    xcaf = None
    try:
        xcaf = _xcaf_load(source)
    except Exception:
        xcaf = None

    if xcaf is not None:
        shape, lookup_solid_meta, lookup_face_color, _xcaf_keepalive = xcaf
    else:
        reader = STEPControl_Reader()
        if reader.ReadFile(source) != IFSelect_RetDone:
            raise ValueError("Open CASCADE could not read this STEP file")
        reader.SetSystemLengthUnit(1.0)  # OCCT length unit expressed in mm
        if reader.TransferRoots() == 0:
            raise ValueError("STEP contains no transferable geometry")
        shape = reader.OneShape()
        lookup_solid_meta = lambda _s: (None, None)
        lookup_face_color = lambda _f: None
        _xcaf_keepalive = None

    if shape.IsNull():
        raise ValueError("STEP contains an empty shape")
    if heal:
        from OCP.ShapeFix import ShapeFix_Shape
        fixer = ShapeFix_Shape(shape)
        fixer.Perform()
        healed = fixer.Shape()
        if not healed.IsNull():
            shape = healed
    mesher = BRepMesh_IncrementalMesh(shape, linear, False, angular, True)
    if not mesher.IsDone():
        raise ValueError("Open CASCADE could not tessellate this shape")

    solids = TopTools_IndexedMapOfShape()
    TopExp.MapShapes_s(shape, TopAbs_SOLID, solids)
    owners = TopTools_IndexedDataMapOfShapeListOfShape()
    TopExp.MapShapesAndAncestors_s(shape, TopAbs_FACE, TopAbs_SOLID, owners)
    solid_tree = []
    solid_colors = {}
    for s_idx in range(1, solids.Extent() + 1):
        s_shape = solids.FindKey(s_idx)
        s_name, s_col = lookup_solid_meta(s_shape)
        if not s_name:
            s_name = f"Solid {s_idx}"
        solid_colors[s_idx] = s_col
        solid_tree.append({
            "id": s_idx,
            "name": s_name,
            "color_rgb": s_col,
            "face_count": 0,
            "triangle_count": 0,
        })

    kinds = {"GeomAbs_Plane": 1, "GeomAbs_Cylinder": 2, "GeomAbs_Cone": 3,
             "GeomAbs_Sphere": 4, "GeomAbs_Torus": 5, "GeomAbs_BSplineSurface": 6,
             "GeomAbs_BezierSurface": 7}
    count = 0
    face_colors = []
    face_meta = []
    with open(destination, "wb") as output, open(destination + ".faces", "wb") as catalog:
        output.write(b"OpenMill STEP / Open CASCADE; units=mm".ljust(80, b"\0"))
        output.write(struct.pack("<I", 0))
        faces = TopExp_Explorer(shape, TopAbs_FACE)
        while faces.More():
            face = TopoDS.Face_s(faces.Current())
            location = TopLoc_Location()
            mesh = BRep_Tool.Triangulation_s(face, location)
            if mesh is None:
                raise ValueError("STEP face has no triangulation")
            transform = location.Transformation()
            triangles = mesh.NbTriangles()
            if triangles <= 0 or count + triangles > max_triangles:
                raise ValueError("STEP face is empty or exceeds the triangle limit")
            parents = owners.FindFromKey(face)
            solid = solids.FindIndex(parents.First()) if parents.Size() == 1 else 0
            surf = BRepAdaptor_Surface(face)
            tname = surf.GetType().name
            kind = kinds.get(tname, 0)
            props = GProp_GProps()
            BRepGProp.SurfaceProperties_s(face, props)
            area_val = float(props.Mass())
            area_mm2 = area_val if math.isfinite(area_val) and area_val >= 0.0 else None
            axis_or_normal = None
            origin_mm = None
            radius_mm = None
            if tname == "GeomAbs_Plane":
                pln = surf.Plane()
                loc = pln.Location()
                d = pln.Axis().Direction()
                sign = -1.0 if face.Orientation() == TopAbs_REVERSED else 1.0
                axis_or_normal = [d.X() * sign, d.Y() * sign, d.Z() * sign]
                origin_mm = [loc.X(), loc.Y(), loc.Z()]
            elif tname == "GeomAbs_Cylinder":
                cyl = surf.Cylinder()
                loc = cyl.Location()
                d = cyl.Axis().Direction()
                axis_or_normal = [d.X(), d.Y(), d.Z()]
                origin_mm = [loc.X(), loc.Y(), loc.Z()]
                r = float(cyl.Radius())
                if math.isfinite(r) and r > 0.0:
                    radius_mm = r
            elif tname == "GeomAbs_Cone":
                cone = surf.Cone()
                loc = cone.Location()
                d = cone.Axis().Direction()
                axis_or_normal = [d.X(), d.Y(), d.Z()]
                origin_mm = [loc.X(), loc.Y(), loc.Z()]
                r = float(cone.RefRadius())
                if math.isfinite(r) and r >= 0.0:
                    radius_mm = r
            elif tname == "GeomAbs_Sphere":
                sph = surf.Sphere()
                loc = sph.Location()
                origin_mm = [loc.X(), loc.Y(), loc.Z()]
                r = float(sph.Radius())
                if math.isfinite(r) and r > 0.0:
                    radius_mm = r
            face_meta.append({
                "area_mm2": area_mm2,
                "axis_or_normal": axis_or_normal,
                "origin_mm": origin_mm,
                "radius_mm": radius_mm,
            })
            f_col = lookup_face_color(face) or (solid_colors.get(solid) if solid != 0 else None)
            face_colors.append(f_col)
            if 1 <= solid <= len(solid_tree):
                solid_tree[solid - 1]["face_count"] += 1
                solid_tree[solid - 1]["triangle_count"] += triangles
            # One record per face in traversal order. Zero means no unique solid owner.
            catalog.write(struct.pack("<IIB", triangles, solid, kind))
            for index in range(1, triangles + 1):
                a, b, c = mesh.Triangle(index).Get()
                if face.Orientation() == TopAbs_REVERSED:
                    b, c = c, b
                points = [mesh.Node(i).Transformed(transform) for i in (a, b, c)]
                coords = [v for p in points for v in (p.X(), p.Y(), p.Z())]
                if not all(math.isfinite(v) and abs(v) < 1e9 for v in coords):
                    raise ValueError("STEP contains invalid or excessive coordinates")
                count += 1
                output.write(struct.pack("<12fH", 0.0, 0.0, 0.0, *coords, 0))
            faces.Next()
        if count == 0:
            raise ValueError("STEP contains no meshable faces")
        output.seek(80)
        output.write(struct.pack("<I", count))

    with open(destination + ".tree.json", "w", encoding="utf-8") as tree_out:
        json.dump({"solids": solid_tree, "face_colors": face_colors, "face_meta": face_meta}, tree_out)


if __name__ == "__main__":
    try:
        limit_memory(2 * 1024**3)
        heal = len(sys.argv) > 6 and sys.argv[6].strip().lower() in ("1", "true", "yes")
        convert(sys.argv[1], sys.argv[2], float(sys.argv[3]), float(sys.argv[4]), int(sys.argv[5]), heal=heal)
    except ImportError as error:
        print(f"STEP import: {error}. Install dependencies with: python -m pip install -r scripts/requirements-step.txt", file=sys.stderr)
        sys.exit(1)
    except MemoryError:
        print("STEP mesher ran out of memory. Increase tolerances or split the model.", file=sys.stderr)
        sys.exit(1)
    except Exception as error:
        print(f"STEP import: {error}", file=sys.stderr)
        sys.exit(1)
