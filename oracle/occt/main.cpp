// Direct OCCT 8.0.1 triangulation of one UV wire per line.
#include <BRepMesh_Delaun.hxx>
#include <BRepMesh_DataStructureOfDelaun.hxx>
#include <iostream>
#include <iomanip>
#include <cstring>
#include <Geom_Circle.hxx>
#include <GeomAdaptor_Curve.hxx>
#include <GCPnts_TangentialDeflection.hxx>
#include <sstream>
#include <STEPControl_Writer.hxx>
#include <BRep_Builder.hxx>
#include <TopExp_Explorer.hxx>
#include <TopoDS_Shell.hxx>
#include <BRepBuilderAPI_MakeFace.hxx>
#include <Geom_BSplineSurface.hxx>
#include <TColgp_Array2OfPnt.hxx>
#include <TColStd_Array1OfInteger.hxx>
#include <TColStd_Array1OfReal.hxx>
#include <TopoDS_Compound.hxx>
#include <Interface_Static.hxx>
#include <BRepPrimAPI_MakeBox.hxx>
#include <BRepPrimAPI_MakeCylinder.hxx>
#include <BRepPrimAPI_MakeCone.hxx>
#include <BRepPrimAPI_MakeSphere.hxx>
#include <BRepPrimAPI_MakeTorus.hxx>
int main(int argc,char** argv){
  if(argc==6){
    double a=std::stod(argv[3]),b=std::stod(argv[4]),h=std::stod(argv[5]);
    std::string kind=argv[2];
    TopoDS_Shape shape;
    STEPControl_Writer writer;
    if(kind=="assembly" || kind=="compound"){
      Interface_Static::SetIVal("write.step.assembly",kind=="assembly"?1:0);
      BRep_Builder builder;
      TopoDS_Compound compound;
      builder.MakeCompound(compound);
      auto box=BRepPrimAPI_MakeBox(a,b,h).Shape();
      builder.Add(compound,box);
      gp_Trsf tr;
      tr.SetTranslation(gp_Vec(a+1,b,h));
      builder.Add(compound,box.Moved(TopLoc_Location(tr)));
      shape=compound;
    }
    else if(kind=="spline" || kind=="flat-spline"){
      TColgp_Array2OfPnt poles(1,3,1,3);
      TColStd_Array1OfReal knots(1,2);
      TColStd_Array1OfInteger mults(1,2);
      knots(1)=0; knots(2)=1;
      mults(1)=mults(2)=3;
      for(int i=1;i<=3;++i)for(int j=1;j<=3;++j)
        poles(i,j)=gp_Pnt(a*(i-1)/2,h*(j-1)/2,kind=="spline" && i==2 && j==2 ? b : 0.);
      Handle(Geom_BSplineSurface) surface=new Geom_BSplineSurface(poles,knots,knots,mults,mults,2,2);
      shape=BRepBuilderAPI_MakeFace(surface,1.e-7).Shape();
    }
    else if(kind=="open"){
      BRep_Builder builder;
      TopoDS_Shell shell;
      builder.MakeShell(shell);
      auto box=BRepPrimAPI_MakeBox(a,b,h).Shape();
      TopExp_Explorer it(box,TopAbs_FACE);
      it.Next();
      for(;it.More();it.Next())builder.Add(shell,it.Current());
      shape=shell;
    }
    else if(kind=="box") shape=BRepPrimAPI_MakeBox(a,b,h).Shape();
    else if(kind=="cylinder") shape=BRepPrimAPI_MakeCylinder(a,h).Shape();
    else if(kind=="cone") shape=BRepPrimAPI_MakeCone(a,b,h).Shape();
    else if(kind=="sphere") shape=BRepPrimAPI_MakeSphere(a).Shape();
    else if(kind=="torus") shape=BRepPrimAPI_MakeTorus(a,b).Shape();
    else return 1;
    if(writer.Transfer(shape,STEPControl_AsIs)!=IFSelect_RetDone)return 2;
    return writer.Write(argv[1])==IFSelect_RetDone?0:3;
  }
  std::string line;
  while(std::getline(std::cin,line)){
    std::istringstream in(line);
    int n=0; in>>n;
    if(n==0){
      double r,start,end,linear,angle;in>>r>>start>>end>>linear>>angle;
      occ::handle<Geom_Circle> c = new Geom_Circle(gp::XOY(),r);
      GeomAdaptor_Curve curve(c);
      GCPnts_TangentialDeflection arc(curve,start,end,angle*0.5,linear*0.5,4,1e-9,linear*0.1);
      for(int j=1;j<=arc.NbPoints();++j){
        auto p=arc.Value(j);
        for(double v:{arc.Parameter(j),p.X(),p.Y()}){
          uint64_t bits;std::memcpy(&bits,&v,8);std::cout<<std::hex<<std::setw(16)<<std::setfill('0')<<bits<<" ";
        }
      }
      std::cout<<std::dec<<std::endl;continue;
    }
    try{
      occ::handle<NCollection_IncAllocator> alloc=new NCollection_IncAllocator();
      occ::handle<BRepMesh_DataStructureOfDelaun> ds=new BRepMesh_DataStructureOfDelaun(alloc,n);
      IMeshData::VectorOfInteger order(n,alloc);
      for(int i=0;i<n;i++){
        double x,y; in>>x>>y;
        order.Append(ds->AddNode(BRepMesh_Vertex(x,y,BRepMesh_Frontier)));
      }
      for(int i=0;i<n;i++)ds->AddLink(BRepMesh_Edge(i+1,(i+1)%n+1,BRepMesh_Frontier));
      BRepMesh_Delaun triangulate(ds,order,-1,-1);
      for(IMeshData::IteratorOfMapOfInteger it(ds->ElementsOfDomain());it.More();it.Next()){
        int a[3];ds->ElementNodes(ds->GetElement(it.Key()),a);
        std::cout<<it.Key()<<":"<<a[0]-1<<","<<a[1]-1<<","<<a[2]-1<<" ";
      }
    }catch(...){std::cout<<"error";}
    std::cout<<std::endl;
  }
}
