package com.mojang.logging;

import org.slf4j.*;

/** Mojang's own library of this name is not here, but plugins ask it for their log. */
public final class LogUtils {
    public static final String FATAL_MARKER_NAME = "FATAL"; public static final Marker FATAL_MARKER = MarkerFactory.getMarker(FATAL_MARKER_NAME);
    public static Logger getLogger() { return LoggerFactory.getLogger(StackWalker.getInstance(StackWalker.Option.RETAIN_CLASS_REFERENCE).getCallerClass()); }
    public static org.apache.logging.log4j.Logger getClassicLogger() { return org.apache.logging.log4j.LogManager.getLogger(StackWalker.getInstance(StackWalker.Option.RETAIN_CLASS_REFERENCE).getCallerClass()); }
    public static Object defer(java.util.function.Supplier<Object> s) { return new Object() { @Override public String toString() { return String.valueOf(s.get()); } }; }
}
