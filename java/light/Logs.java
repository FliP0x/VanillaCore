package light;

import java.util.concurrent.ConcurrentHashMap;
import java.util.logging.*;
import org.slf4j.*;
import org.slf4j.event.EventConstants;
import org.slf4j.helpers.*;
import org.slf4j.spi.*;

/** Whatever plugins write through SLF4J goes the way of everything else. */
public final class Logs implements SLF4JServiceProvider {
    private final IMarkerFactory markers = new BasicMarkerFactory(); private final MDCAdapter mdc = new NOPMDCAdapter(); private final ConcurrentHashMap<String, org.slf4j.Logger> all = new ConcurrentHashMap<>();
    public ILoggerFactory getLoggerFactory() { return n -> all.computeIfAbsent(n, One::new); } public IMarkerFactory getMarkerFactory() { return markers; } public MDCAdapter getMDCAdapter() { return mdc; } public String getRequestedApiVersion() { return "2.0.99"; } public void initialize() { }
    static final class One extends LegacyAbstractLogger {
        private final transient java.util.logging.Logger to; One(String n) { name = n; to = java.util.logging.Logger.getLogger(n); }
        public boolean isTraceEnabled() { return false; } public boolean isDebugEnabled() { return to.isLoggable(Level.FINE); } public boolean isInfoEnabled() { return to.isLoggable(Level.INFO); } public boolean isWarnEnabled() { return true; } public boolean isErrorEnabled() { return true; }
        protected String getFullyQualifiedCallerName() { return null; } protected void handleNormalizedLoggingCall(org.slf4j.event.Level l, Marker m, String s, Object[] a, Throwable t) { to.log(l.toInt() >= EventConstants.ERROR_INT ? Level.SEVERE : l.toInt() >= EventConstants.WARN_INT ? Level.WARNING : l.toInt() >= EventConstants.INFO_INT ? Level.INFO : Level.FINE, MessageFormatter.basicArrayFormat(s, a), t); }
    }
}
