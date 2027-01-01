// parts OUTDIR: ordinary machine parts as STEP files for tessellation.py
#include "BRepPrimAPI_MakeBox.hxx"
#include "BRepPrimAPI_MakeCylinder.hxx"
#include "BRepPrimAPI_MakeCone.hxx"
#include "BRepPrimAPI_MakeSphere.hxx"
#include "BRepPrimAPI_MakeTorus.hxx"
#include "BRepPrimAPI_MakePrism.hxx"
#include "BRepPrimAPI_MakeRevol.hxx"
#include "BRepAlgoAPI_Cut.hxx"
#include "BRepAlgoAPI_Fuse.hxx"
#include "BRepAlgoAPI_Common.hxx"
#include "BRepFilletAPI_MakeFillet.hxx"
#include "BRepFilletAPI_MakeChamfer.hxx"
#include "BRepOffsetAPI_ThruSections.hxx"
#include "BRepOffsetAPI_MakePipe.hxx"
#include "BRepBuilderAPI_MakeEdge.hxx"
#include "BRepBuilderAPI_MakeWire.hxx"
#include "BRepBuilderAPI_MakeFace.hxx"
#include "BRepBuilderAPI_MakePolygon.hxx"
#include "GeomAPI_PointsToBSpline.hxx"
#include "Geom_BSplineCurve.hxx"
#include "STEPControl_Writer.hxx"
#include "TopExp_Explorer.hxx"
#include "TopoDS.hxx"
#include "TopoDS_Edge.hxx"
#include "gp_Circ.hxx"
#include "gp_Elips.hxx"
#include "gp_Ax2.hxx"
#include "TColgp_Array1OfPnt.hxx"
#include <iostream>
#include <map>
#include <string>
typedef gp_Ax2 A; typedef gp_Pnt P; typedef gp_Dir D;
static TopoDS_Shape box(double x,double y,double z,P p=P(0,0,0)){return BRepPrimAPI_MakeBox(p,x,y,z).Shape();}
static TopoDS_Shape cyl(double r,double h,P p=P(0,0,0),D d=D(0,0,1)){return BRepPrimAPI_MakeCylinder(A(p,d),r,h).Shape();}
static TopoDS_Shape cut(TopoDS_Shape a,TopoDS_Shape b){return BRepAlgoAPI_Cut(a,b).Shape();}
static TopoDS_Shape fuse(TopoDS_Shape a,TopoDS_Shape b){return BRepAlgoAPI_Fuse(a,b).Shape();}
static TopoDS_Shape round(TopoDS_Shape s,double r,int every=1){BRepFilletAPI_MakeFillet f(s);int i=0;for(TopExp_Explorer e(s,TopAbs_EDGE);e.More();e.Next())if(i++%(2*every)==0)f.Add(r,TopoDS::Edge(e.Current()));return f.Shape();}
static TopoDS_Wire circle(double r,P p){return BRepBuilderAPI_MakeWire(BRepBuilderAPI_MakeEdge(gp_Circ(A(p,D(0,0,1)),r)).Edge()).Wire();}
static TopoDS_Wire square(double a,double z){BRepBuilderAPI_MakePolygon w;w.Add(P(-a,-a,z));w.Add(P(a,-a,z));w.Add(P(a,a,z));w.Add(P(-a,a,z));w.Close();return w.Wire();}
static TopoDS_Edge spline(std::initializer_list<P> l){TColgp_Array1OfPnt a(1,(int)l.size());int i=1;for(auto&p:l)a(i++)=p;return BRepBuilderAPI_MakeEdge(GeomAPI_PointsToBSpline(a).Curve()).Edge();}
int main(int c,char**v){
 std::map<std::string,std::function<TopoDS_Shape()>> m;
 m["plate"]=[]{auto s=box(40,20,5);for(int i=0;i<4;i++)s=cut(s,cyl(1.5+.3*i,9,P(6+9*i,7+2*i,-2)));return s;};
 m["roundbox"]=[]{return round(box(30,20,10),2);};
 m["roundtop"]=[]{return round(box(30,20,10),2.5,3);};
 m["chamfer"]=[]{auto s=box(30,20,10);BRepFilletAPI_MakeChamfer f(s);int i=0;for(TopExp_Explorer e(s,TopAbs_EDGE);e.More();e.Next())if(i++%4==0)f.Add(1.5,TopoDS::Edge(e.Current()));return TopoDS_Shape(f.Shape());};
 m["tee"]=[]{return fuse(cyl(5,30),cyl(3,20,P(0,0,15),D(1,0,0)));};
 m["tube"]=[]{return cut(cyl(8,20),cyl(6,30,P(0,0,-5)));};
 m["crosshole"]=[]{return cut(cyl(8,20),cyl(2,40,P(-20,0,10),D(1,0,0)));};
 m["countersink"]=[]{return cut(cut(box(20,20,8),cyl(2,20,P(10,10,-5))),BRepPrimAPI_MakeCone(A(P(10,10,5),D(0,0,1)),2,5,3).Shape());};
 m["halfball"]=[]{return cut(BRepPrimAPI_MakeSphere(10).Shape(),box(40,40,40,P(-20,-20,-40)));};
 m["ballinbox"]=[]{return cut(box(20,20,10),BRepPrimAPI_MakeSphere(P(10,10,10),6).Shape());};
 m["ring"]=[]{return cut(BRepPrimAPI_MakeTorus(10,3).Shape(),box(40,40,40,P(-20,-20,0)));};
 m["loft"]=[]{BRepOffsetAPI_ThruSections t(true,false);t.AddWire(square(8,0));t.AddWire(circle(5,P(0,0,15)));return TopoDS_Shape(t.Shape());};
 m["smoothloft"]=[]{BRepOffsetAPI_ThruSections t(true,false);t.AddWire(circle(8,P(0,0,0)));t.AddWire(circle(4,P(1,0,10)));t.AddWire(circle(7,P(0,2,20)));return TopoDS_Shape(t.Shape());};
 m["vase"]=[]{auto e=spline({P(5,0,0),P(9,0,8),P(4,0,16),P(7,0,25)});BRepBuilderAPI_MakeWire w(BRepBuilderAPI_MakeEdge(P(0,0,0),P(5,0,0)).Edge(),e,BRepBuilderAPI_MakeEdge(P(7,0,25),P(0,0,25)).Edge(),BRepBuilderAPI_MakeEdge(P(0,0,25),P(0,0,0)).Edge());return TopoDS_Shape(BRepPrimAPI_MakeRevol(BRepBuilderAPI_MakeFace(w.Wire()).Face(),gp_Ax1(P(0,0,0),D(0,0,1))).Shape());};
 m["wing"]=[]{auto e=spline({P(0,0,0),P(5,6,0),P(15,7,0),P(30,0,0)});BRepBuilderAPI_MakeWire w(e,BRepBuilderAPI_MakeEdge(P(30,0,0),P(0,0,0)).Edge());return TopoDS_Shape(BRepPrimAPI_MakePrism(BRepBuilderAPI_MakeFace(w.Wire()).Face(),gp_Vec(0,0,20)).Shape());};
 m["pipe"]=[]{auto e=spline({P(0,0,0),P(0,0,10),P(10,0,20),P(25,5,20)});return TopoDS_Shape(BRepOffsetAPI_MakePipe(BRepBuilderAPI_MakeWire(e).Wire(),BRepBuilderAPI_MakeFace(circle(2,P(0,0,0))).Face()).Shape());};
 m["ellipse"]=[]{return TopoDS_Shape(BRepPrimAPI_MakePrism(BRepBuilderAPI_MakeFace(BRepBuilderAPI_MakeWire(BRepBuilderAPI_MakeEdge(gp_Elips(A(P(0,0,0),D(0,0,1)),10,6)).Edge()).Wire()).Face(),gp_Vec(0,3,12)).Shape());};
 m["slot"]=[]{auto s=fuse(fuse(box(20,6,5,P(0,-3,0)),cyl(3,5)),cyl(3,5,P(20,0,0)));return cut(s,cyl(1.2,9,P(0,0,-1)));};
 m["roundtee"]=[]{auto s=fuse(box(30,30,4),box(4,30,20,P(13,0,4)));BRepFilletAPI_MakeFillet f(s);int i=0;for(TopExp_Explorer e(s,TopAbs_EDGE);e.More();e.Next(),i++)if(i==20||i==24||i==28)f.Add(2,TopoDS::Edge(e.Current()));return TopoDS_Shape(f.Shape());};
 m["cubesphere"]=[]{return BRepAlgoAPI_Common(box(16,16,16,P(-8,-8,-8)),BRepPrimAPI_MakeSphere(10).Shape()).Shape();};
 for(auto&[n,f]:m){ try{ STEPControl_Writer w; w.Transfer(f(),STEPControl_AsIs); w.Write((std::string(v[1])+"/"+n+".step").c_str()); }catch(...){ std::cerr<<"FAIL "<<n<<"\n"; } }
}
