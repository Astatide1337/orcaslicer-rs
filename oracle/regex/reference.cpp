#include <boost/regex.hpp>
#include <chrono>
#include <iostream>
#include <type_traits>
static_assert(BOOST_VERSION == 108400);
using namespace std;
static_assert(
    is_base_of_v<boost::cpp_regex_traits<char>, boost::regex::traits_type>);
string unhex(string s) {
  string x;
  for (size_t i = 0; i + 1 < s.size(); i += 2)
    x += char(stoi(s.substr(i, 2), nullptr, 16));
  return x;
}
string hexstr(const string &s) {
  string x;
  for (unsigned char b : s) {
    x += "0123456789abcdef"[b / 16];
    x += "0123456789abcdef"[b % 16];
  }
  return x;
}
void print(const boost::smatch &m, const string &s) {
  cout << "[";
  for (auto &g : m)
    if (g.matched)
      cout << g.first - s.begin() << "," << g.second - s.begin() << ";";
    else
      cout << "-;";
  cout << "]";
}
int main(int argc, char **) {
  if (argc > 1) {
    boost::regex r(".*PRINTER_MODEL_MK4IS.*");
    string s = "  PRINTER_VENDOR_PRUSA3D  PRINTER_MODEL_MK4IS  ";
    int n = 0;
    auto t = chrono::steady_clock::now();
    for (int i = 0; i < 1000000; i++)
      n += boost::regex_match(s, r);
    cout << n << " "
         << chrono::duration<double>(chrono::steady_clock::now() - t).count()
         << endl;
    return 0;
  }
  ios::sync_with_stdio(false);
  cin.tie(nullptr);
  string p, t, f;
  while (cin >> p >> t >> f) {
    try {
      boost::regex r(unhex(p));
      string s = unhex(t);
      boost::smatch m;
      if (boost::regex_match(s, m, r))
        print(m, s);
      cout << "|";
      if (boost::regex_search(s, m, r))
        print(m, s);
      cout << "|";
      for (boost::sregex_iterator i(s.begin(), s.end(), r), end; i != end; ++i)
        print(*i, s);
      cout << "|" << hexstr(boost::regex_replace(s, r, unhex(f)));
    } catch (boost::regex_error &e) {
      cout << "E" << e.code() << "," << e.position() << " " << hexstr(e.what());
    } catch (exception &e) {
      cout << "X" << hexstr(e.what());
    }
    cout << "\n";
  }
}
