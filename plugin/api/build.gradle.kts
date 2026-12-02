import org.gradle.jvm.toolchain.JavaLanguageVersion

plugins {
    `java-library`
    `maven-publish`
}

// Same version as the plugin. On JitPack, GROUP/VERSION come from its build environment; as the
// repo's only artifact, JitPack serves it as com.github.bladestech:VibeMAP:<tag>.
group = System.getenv("GROUP")?.let { "$it.VibeMAP" } ?: "dev.vibemap"
version = System.getenv("VERSION") ?: rootProject.version
description = "VibeMAP plugin API: layers, markers, widgets and particle effects"

base {
    archivesName = "vibemap-api"
}

java {
    toolchain {
        languageVersion = JavaLanguageVersion.of(25)
    }
    withSourcesJar()
    withJavadocJar()
}

repositories {
    maven("https://repo.papermc.io/repository/maven-public/")
    mavenCentral()
}

dependencies {
    // Provided by the server at runtime; addons use this module as compileOnly too.
    compileOnly("io.papermc.paper:paper-api:26.1.2.build.74-stable")
    compileOnly("com.google.code.gson:gson:2.13.1")

    testImplementation("org.junit.jupiter:junit-jupiter:5.11.4")
    testRuntimeOnly("org.junit.platform:junit-platform-launcher")
    testImplementation("com.google.code.gson:gson:2.13.1")
    testImplementation("io.papermc.paper:paper-api:26.1.2.build.74-stable")
}

tasks.withType<JavaCompile>().configureEach {
    options.encoding = "UTF-8"
    options.release = 25
}

tasks.javadoc {
    (options as StandardJavadocDocletOptions).apply {
        encoding = "UTF-8"
        windowTitle = "VibeMAP API ${project.version}"
        docTitle = "VibeMAP API ${project.version}"
        addStringOption("Xdoclint:all,-missing", "-quiet")
    }
}

tasks.test {
    useJUnitPlatform()
}

publishing {
    publications {
        create<MavenPublication>("api") {
            artifactId = "vibemap-api"
            from(components["java"])
            pom {
                name = "VibeMAP API"
                description = project.description
                url = "https://github.com/bladestech/VibeMAP"
                licenses {
                    license {
                        name = "MIT"
                        url = "https://github.com/bladestech/VibeMAP/blob/main/LICENSE"
                    }
                }
                scm {
                    url = "https://github.com/bladestech/VibeMAP"
                }
            }
        }
    }
}
