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
int main(){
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
