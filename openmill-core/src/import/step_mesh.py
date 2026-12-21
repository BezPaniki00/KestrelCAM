"""Embedded STEP -> binary STL adapter. Run by step.rs in an isolated process.

Requires cadquery-ocp==7.8.1.1.post1. All geometry is transferred in millimetres.
No input is evaluated as Python. Paths and tolerances are separate argv values.
"""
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


def convert(source, destination, linear, angular, max_triangles):
    from OCP.BRep import BRep_Tool
    from OCP.BRepAdaptor import BRepAdaptor_Surface
    from OCP.BRepMesh import BRepMesh_IncrementalMesh
    from OCP.IFSelect import IFSelect_RetDone
    from OCP.STEPControl import STEPControl_Reader
    from OCP.TopAbs import TopAbs_FACE, TopAbs_REVERSED, TopAbs_SOLID
    from OCP.TopExp import TopExp, TopExp_Explorer
    from OCP.TopTools import TopTools_IndexedMapOfShape, TopTools_IndexedDataMapOfShapeListOfShape
    from OCP.TopLoc import TopLoc_Location
    from OCP.TopoDS import TopoDS

    reader = STEPControl_Reader()
    if reader.ReadFile(source) != IFSelect_RetDone:
        raise ValueError("Open CASCADE could not read this STEP file")
    reader.SetSystemLengthUnit(1.0)  # OCCT length unit expressed in mm
    if reader.TransferRoots() == 0:
        raise ValueError("STEP contains no transferable geometry")
    shape = reader.OneShape()
    if shape.IsNull():
        raise ValueError("STEP contains an empty shape")
    mesher = BRepMesh_IncrementalMesh(shape, linear, False, angular, True)
    if not mesher.IsDone():
        raise ValueError("Open CASCADE could not tessellate this shape")

    solids = TopTools_IndexedMapOfShape()
    TopExp.MapShapes_s(shape, TopAbs_SOLID, solids)
    owners = TopTools_IndexedDataMapOfShapeListOfShape()
    TopExp.MapShapesAndAncestors_s(shape, TopAbs_FACE, TopAbs_SOLID, owners)
    kinds = {"GeomAbs_Plane": 1, "GeomAbs_Cylinder": 2, "GeomAbs_Cone": 3,
             "GeomAbs_Sphere": 4, "GeomAbs_Torus": 5, "GeomAbs_BSplineSurface": 6,
             "GeomAbs_BezierSurface": 7}
    count = 0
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
            kind = kinds.get(BRepAdaptor_Surface(face).GetType().name, 0)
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


if __name__ == "__main__":
    try:
        limit_memory(2 * 1024**3)
        convert(sys.argv[1], sys.argv[2], float(sys.argv[3]), float(sys.argv[4]), int(sys.argv[5]))
    except ImportError as error:
        print(f"STEP import: {error}. Install dependencies with: python -m pip install -r scripts/requirements-step.txt", file=sys.stderr)
        sys.exit(1)
    except MemoryError:
        print("STEP mesher ran out of memory. Increase tolerances or split the model.", file=sys.stderr)
        sys.exit(1)
    except Exception as error:
        print(f"STEP import: {error}", file=sys.stderr)
        sys.exit(1)
