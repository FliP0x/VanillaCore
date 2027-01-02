package io.papermc.paper.plugin.loader.library.impl;

import io.papermc.paper.plugin.loader.library.*;
import java.util.*;
import org.eclipse.aether.graph.Dependency;
import org.eclipse.aether.repository.RemoteRepository;

/** Fetches the libraries of plugins, without all of Maven. */
public class MavenLibraryResolver implements ClassPathLibrary {
    public static final String MAVEN_CENTRAL_DEFAULT_MIRROR = "https://repo.maven.apache.org/maven2/";
    private final List<String> what = new ArrayList<>(), from = new ArrayList<>();
    public void addDependency(Dependency d) { what.add(d.getArtifact().toString()); }
    public void addRepository(RemoteRepository r) { from.add(r.getUrl()); }
    public void register(LibraryStore to) throws LibraryLoadingException { for (var p : light.Shared.library(what, from)) to.addLibrary(p); }
}
