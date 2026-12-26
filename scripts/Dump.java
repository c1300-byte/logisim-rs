import com.cburch.logisim.file.*;
import com.cburch.logisim.circuit.*;
import com.cburch.logisim.comp.*;
import java.io.File;
public class Dump {
  public static void main(String[] a) throws Exception {
    System.setProperty("java.awt.headless", "true");
    var loader = new Loader(null) { @Override public void showError(String s) { System.out.println("LOADER: " + s); } };
    var file = loader.openLogisimFile(new File(a[0]));
    for (var circ : file.getCircuits()) {
      for (var comp : circ.getNonWires()) {
        if (a.length > 1 && !comp.getFactory().getName().equals(a[1])) continue;
        var sb = new StringBuilder(circ.getName() + " " + comp.getFactory().getName() + " " + comp.getLocation() + ":");
        var ends = new java.util.ArrayList<>(comp.getEnds()); ends.sort((x,y) -> x.getLocation().getX() != y.getLocation().getX() ? x.getLocation().getX() - y.getLocation().getX() : x.getLocation().getY() - y.getLocation().getY()); for (var e : ends) sb.append(" " + e.getLocation() + (e.isInput() ? "i" : "") + (e.isOutput() ? "o" : "") + "w" + e.getWidth().getWidth());
        System.out.println(sb);
      }
    }
    System.exit(0);
  }
}
